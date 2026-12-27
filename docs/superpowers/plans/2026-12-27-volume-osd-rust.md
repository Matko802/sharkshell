# Rust Volume OSD Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the desktop `VolumeOSD` QML popup with a native Rust layer-surface OSD that matches its look, timing, input, and sound behavior 1:1.

**Architecture:** Add a self-contained `volume_osd` module for trigger state, timers, slider input/animation, card animation/drawing, and outcome commands. Wire it into `App` with on-demand per-output 380x200 bottom overlay surfaces, blur/input regions, and audio-event triggering. Remove only the desktop QML OSD; the lock-screen `VolumeCard.qml` stays.

**Tech Stack:** Rust 2024, wayland-client/smithay-client-toolkit, tiny_skia, fontdue, serde_json, calloop.

**Spec:** `docs/superpowers/specs/2026-12-27-volume-osd-rust-design.md`

## Global Constraints

- No code comments anywhere: no line, block, or doc comments.
- Preserve existing uncommitted or unrelated work.
- Do not change the lock screen, `config/modules/VolumeCard.qml`, settings menu slider, clock menu, or control center.
- Keep `config/modules/VolumeCard.qml` for `config/modules/Lock.qml`.
- No shared overlay/slider refactor and no new GPU shader command kinds.
- Match QML geometry, colors, easing, timing, and input at logical scale, including fractional scaling snapping.
- Test command from the repository root:
  `export PKG_CONFIG_PATH=/nix/store/3wsvmnw5q6615fmasaca8bdwdiaq0zgp-libxkbcommon-1.13.2-dev/lib/pkgconfig && nix shell nixpkgs#pkg-config nixpkgs#libxkbcommon nixpkgs#cargo nixpkgs#rustc nixpkgs#cmake nixpkgs#nasm nixpkgs#gcc nixpkgs#gnumake -c cargo test --release --manifest-path sharkshelld/Cargo.toml`

## Review Focus

- Popup must stay hidden and silent while locked, while control center is open, or during the first 1500 ms after startup; covered in Task 2.
- Volume changes while the popup is hidden/unloaded must not pulse the wavy slider on first render after creation; covered in Task 3.
- Cancel/leave while dragging must send the matching `-1` drag delta exactly once and never leave sound suppression or drag state stuck; covered in Tasks 3 and 6.
- Muted at zero/negative volume with `muted == false` must draw the low-volume icon on the muted-colored circle; covered in Task 4.
- Retriggering during the 520 ms exit window must cancel teardown and restart the 1800 ms hide timer; covered in Task 2.

---

### Task 1: Theme Roles And Slider-Drag State

**Files:**
- Modify: `sharkshelld/src/bar/model.rs`
- Test: inline `#[cfg(test)] mod tests` in `sharkshelld/src/bar/model.rs`

**Interfaces:**
- Consumes: existing `Theme`, `DaemonState::apply_message`, `DaemonState::apply_theme`.
- Produces: `Theme.error_container: Color`, `Theme.on_error_container: Color`, `DaemonState.control_slider_drags: i64`.

- [ ] **Step 1: Add failing model tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn theme_parses_error_container_roles() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "theme",
            "roles": {
                "error_container": "#123456",
                "on_error_container": "#abcdef"
            }
        })));
        assert_eq!(state.theme.error_container, Color::from_hex("#123456", 1.0));
        assert_eq!(state.theme.on_error_container, Color::from_hex("#abcdef", 1.0));
    }

    #[test]
    fn ui_state_parses_slider_drag_count() {
        let mut state = DaemonState::default();
        assert!(state.apply_message(&json!({
            "type": "ui_state",
            "control_slider_drags": 2
        })));
        assert_eq!(state.control_slider_drags, 2);
        assert!(!state.apply_message(&json!({
            "type": "ui_state",
            "control_slider_drags": 2
        })));
        assert!(state.apply_message(&json!({
            "type": "ui_state",
            "control_slider_drags": 0
        })));
        assert_eq!(state.control_slider_drags, 0);
    }
}
```

- [ ] **Step 2: Run the tests and verify they fail**

Run the test command with filter `bar::model::tests`.
Expected: compile failure for missing `error_container`, `on_error_container`, and `control_slider_drags`.

- [ ] **Step 3: Implement the fields and parsing**

Add `error_container` defaulting to `#93000a` and `on_error_container` defaulting to `#ffdad6` to `Theme` and `Default`. Read `error_container` and `on_error_container` from `roles` in `apply_theme`. Add `control_slider_drags: i64` defaulting to `0` to `DaemonState`, parse it in a new `"ui_state"` arm using `unwrap_or(self.control_slider_drags)`, and return `next != self.control_slider_drags`.

- [ ] **Step 4: Run the tests and verify they pass**

Run the test command with filter `bar::model::tests`.
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add sharkshelld/src/bar/model.rs
git commit -m "add volume osd theme roles and slider drag state"
```

---

### Task 2: Volume OSD Trigger And Lifetime

**Files:**
- Create: `sharkshelld/src/bar/volume_osd.rs`
- Modify: `sharkshelld/src/bar/mod.rs` (add `mod volume_osd;`)
- Test: inline `#[cfg(test)] mod tests` in `sharkshelld/src/bar/volume_osd.rs`

**Interfaces:**
- Consumes: `AudioState` from `bar::model`, `Instant`.
- Produces:
  - `pub const CARD_WIDTH: f32 = 380.0`, `pub const CARD_HEIGHT: f32 = 56.0`, `pub const SURFACE_WIDTH: f32 = 380.0`, `pub const SURFACE_HEIGHT: f32 = 200.0`
  - `pub enum VolumeHit { Icon, Slider }`
  - `pub struct VolumeOutcome { pub redraw: bool, pub show_surfaces: bool, pub destroy_surfaces: bool, pub play_sound: bool, pub set_volume: Option<i32>, pub toggle_mute: bool, pub slider_delta: i64 }` deriving `Clone, Debug, Default, PartialEq, Eq`
  - `VolumeOsd::new(now: Instant) -> Self`
  - `VolumeOsd::on_audio(&mut self, now: Instant, prev: &AudioState, next: &AudioState, locked: bool, control_open: bool, slider_drags: i64) -> VolumeOutcome`
  - `VolumeOsd::tick(&mut self, now: Instant) -> VolumeOutcome`
  - `VolumeOsd::begin_enter(&mut self, now: Instant)`
  - `VolumeOsd::enter_pending(&self) -> bool`
  - `VolumeOsd::visible(&self, now: Instant) -> bool`
  - `VolumeOsd::animating(&self, now: Instant) -> bool`
  - `VolumeOsd::next_deadline(&self, now: Instant) -> Option<Duration>`
  - `VolumeOsd::mark_ready(&mut self)`

- [ ] **Step 1: Write failing trigger and lifecycle tests**

```rust
fn audio(vol: i32, muted: bool) -> AudioState {
    AudioState { vol, muted, has_streams: true }
}

#[test]
fn trigger_gates_and_change_kind_match_qml() {
    let t0 = Instant::now();
    let mut osd = VolumeOsd::new(t0);
    let armed = t0 + Duration::from_millis(1500);
    let mut out = osd.on_audio(
        armed - Duration::from_millis(1),
        &audio(50, false),
        &audio(55, false),
        false,
        false,
        0,
    );
    assert!(!out.show_surfaces && !out.redraw && !out.play_sound);
    out = osd.on_audio(armed, &audio(50, false), &audio(55, false), true, false, 0);
    assert!(!out.show_surfaces && !out.play_sound);
    out = osd.on_audio(armed, &audio(50, false), &audio(55, false), false, true, 0);
    assert!(!out.show_surfaces && !out.play_sound);
    let mut streams = audio(50, false);
    streams.has_streams = false;
    out = osd.on_audio(armed, &streams, &audio(50, false), false, false, 0);
    assert!(!out.show_surfaces && !out.play_sound);
    out = osd.on_audio(armed, &audio(50, false), &audio(55, false), false, false, 1);
    assert!(out.show_surfaces && out.redraw);
    assert!(osd.enter_pending());
    assert!(!out.play_sound);
}

#[test]
fn trigger_cancels_exit_and_respects_1800_520_timers() {
    let t0 = Instant::now();
    let start = t0 + Duration::from_millis(1500);
    let mut osd = VolumeOsd::new(t0);
    let out = osd.on_audio(start, &audio(10, false), &audio(20, false), false, false, 0);
    assert!(out.show_surfaces && out.play_sound);
    assert!(!osd.visible(start));
    osd.begin_enter(start);
    assert!(osd.visible(start));
    let hide_at = start + Duration::from_millis(1800);
    assert!(!osd.tick(hide_at - Duration::from_millis(1)).redraw);
    assert!(osd.tick(hide_at).redraw);
    assert!(osd.visible(hide_at));
    assert!(osd.visible(hide_at + Duration::from_millis(519)));
    let retrigger = hide_at + Duration::from_millis(100);
    let out = osd.on_audio(retrigger, &audio(20, false), &audio(30, false), false, false, 0);
    assert!(out.redraw);
    assert!(osd.tick(hide_at + Duration::from_millis(520)).destroy_surfaces == false);
    let new_hide = retrigger + Duration::from_millis(1800);
    assert!(osd.visible(new_hide));
    assert!(!osd.tick(new_hide).destroy_surfaces);
    let done = osd.tick(new_hide + Duration::from_millis(520));
    assert!(done.destroy_surfaces && done.redraw);
    assert!(!osd.visible(new_hide + Duration::from_millis(520)));
}

#[test]
fn sound_debounces_150ms_and_rearms() {
    let t0 = Instant::now();
    let start = t0 + Duration::from_millis(1500);
    let mut osd = VolumeOsd::new(t0);
    assert!(osd.on_audio(start, &audio(10, false), &audio(20, false), false, false, 0).play_sound);
    assert!(!osd.on_audio(start + Duration::from_millis(100), &audio(20, false), &audio(30, false), false, false, 0).play_sound);
    assert!(osd.on_audio(start + Duration::from_millis(150), &audio(30, false), &audio(40, false), false, false, 0).play_sound);
}
```

- [ ] **Step 2: Run the tests and verify they fail**

Run the test command with filter `bar::volume_osd::tests`.
Expected: compile failure because the module/types do not exist.

- [ ] **Step 3: Implement the trigger, timer, and sound-gate state**

Use `ARM_DELAY = 1500 ms`, `HIDE_DELAY = 1800 ms`, `EXIT_DURATION = 520 ms`, and sound debounce `150 ms`. Trigger only when `now >= arm_at`, not `locked`, not `control_open`, and `prev.vol != next.vol || prev.muted != next.muted`. On trigger always update slider state from `next` first (Task 3), then set `shown = true`, restart `hide_at = now + 1800 ms`, cancel any exit, set `show_surfaces = true`, `redraw = true`, and `play_sound = slider_drags == 0` with the 150 ms debounce. If the card was not visible (`!visible(now)`) set `enter_pending = true`; if it was visible (retrigger during the exit transition) start the open transition immediately, retargeting card/slider animations from their current values. `begin_enter` clears `enter_pending` and starts the open transition from the current hidden or in-flight values. `tick` returns `redraw = true` only on lifecycle transitions: starting exit at `hide_at` (set `shown = false`, start 520 ms exit values on card animation, keep card visible until `exit_until`), clearing held state, clearing wave hold, and at `exit_until` clearing visible state, resetting slider readiness/transient/color-animation seed state and returning `destroy_surfaces = true` once. `visible(now)` is true only when not `enter_pending` and either shown or `now < exit_until`. `next_deadline` returns the nearest hide/exit/wave/hold/animation deadline. `animating(now)` returns whether a visual animation or the wave phase loop is active. Deadline evaluators such as `visible`, `animating`, `wave_amount`, and `slider_shown` must treat expired timers/timeouts analytically from `now`, without requiring `tick` to have run, because tests call them directly between ticks.

- [ ] **Step 4: Run the tests and verify they pass**

Run the test command with filter `bar::volume_osd::tests`.
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add sharkshelld/src/bar/volume_osd.rs sharkshelld/src/bar/mod.rs
git commit -m "add volume osd trigger and lifetime state"
```

---

### Task 3: Slider State, Input, Wave, And Commands

**Files:**
- Modify: `sharkshelld/src/bar/volume_osd.rs`
- Test: inline tests in `sharkshelld/src/bar/volume_osd.rs`

**Interfaces:**
- Consumes: Task 2 state and `VolumeOutcome`; `AudioState`; `serde_json::json`.
- Produces:
  - `pub struct SliderGeometry { pub track_h: f32, pub handle_w: f32, pub handle_h: f32, pub gap: f32, pub handle_x: f32, pub fill: f32, pub remaining_x: f32, pub remaining_opacity: f32 }` deriving `Clone, Copy, Debug, PartialEq`
  - `pub fn outcome_messages(outcome: &VolumeOutcome) -> Vec<serde_json::Value>`
  - `VolumeOsd::hit_at(&self, x: f32, y: f32) -> Option<VolumeHit>` in card-local logical coordinates
  - `VolumeOsd::slider_geometry(&self, width: f32, scale: f32, audio: &AudioState, now: Instant) -> SliderGeometry`
  - `VolumeOsd::slider_shown(&self, audio: &AudioState, now: Instant) -> f32`
  - `VolumeOsd::wave_amount(&self, now: Instant) -> f32`
  - `VolumeOsd::pointer_press(&mut self, x: f32, y: f32, audio: &AudioState, now: Instant) -> VolumeOutcome`
  - `VolumeOsd::pointer_motion(&mut self, x: f32, audio: &AudioState, now: Instant) -> VolumeOutcome`
  - `VolumeOsd::pointer_release(&mut self, x: f32, y: f32, audio: &AudioState, now: Instant) -> VolumeOutcome`
  - `VolumeOsd::pointer_cancel(&mut self) -> VolumeOutcome`
  - `VolumeOsd::wheel(&mut self, up: bool, audio: &AudioState, now: Instant) -> VolumeOutcome`
  - `VolumeOsd::is_dragging(&self) -> bool`
  - Pointer methods take card-local logical coordinates; slider-local x is `x - 64.0` and value is `clamp(slider_x / 242.0, 0, 1)`.

- [ ] **Step 1: Write failing slider tests**

```rust
fn card_x_for_slider(v: f32) -> f32 {
    64.0 + v * 242.0
}

fn shown_osd(t0: Instant) -> VolumeOsd {
    let start = t0 + Duration::from_millis(1500);
    let mut osd = VolumeOsd::new(t0);
    osd.on_audio(start, &audio(49, false), &audio(50, false), false, false, 0);
    osd.begin_enter(start);
    osd.mark_ready();
    osd
}

#[test]
fn slider_geometry_matches_cslider_36px_metrics() {
    let t0 = Instant::now();
    let mut osd = VolumeOsd::new(t0);
    let g = osd.slider_geometry(242.0, 1.0, &audio(50, false), t0);
    assert_eq!((g.track_h, g.handle_w, g.handle_h, g.gap), (6.0, 4.0, 18.0, 6.0));
    assert_eq!((g.handle_x, g.fill, g.remaining_x), (119.0, 113.0, 129.0));
    assert_eq!(g.remaining_opacity, 1.0);
    let scaled = osd.slider_geometry(242.0, 1.5, &audio(50, false), t0);
    assert!((scaled.track_h - 6.6667).abs() < 0.01);
    assert!((scaled.handle_h - 18.6667).abs() < 0.01);
    let end = osd.slider_geometry(242.0, 1.0, &audio(100, false), t0);
    assert_eq!(end.remaining_opacity, 0.0);
}

#[test]
fn drag_motion_release_and_cancel_emit_ordered_commands() {
    let t0 = Instant::now();
    let start = t0 + Duration::from_millis(1500);
    let mut osd = shown_osd(t0);
    let out = osd.pointer_press(card_x_for_slider(0.25), 28.0, &audio(50, false), start + Duration::from_millis(10));
    assert_eq!(out.set_volume, Some(25));
    assert_eq!(out.slider_delta, 1);
    assert!(out.redraw);
    assert_eq!(outcome_messages(&out), vec![
        serde_json::json!({"op": "ui.control.sliderDrags", "delta": 1}),
        serde_json::json!({"op": "audio.setVol", "value": 25})
    ]);
    let out = osd.pointer_motion(card_x_for_slider(0.75), &audio(50, false), start + Duration::from_millis(20));
    assert_eq!((out.set_volume, out.slider_delta), (Some(75), 0));
    let out = osd.pointer_release(card_x_for_slider(0.75), 28.0, &audio(50, false), start + Duration::from_millis(30));
    assert_eq!(out.slider_delta, -1);
    assert_eq!(outcome_messages(&out), vec![serde_json::json!({"op": "ui.control.sliderDrags", "delta": -1})]);
    assert!(!osd.is_dragging());
    assert_eq!(osd.slider_shown(&audio(50, false), start + Duration::from_millis(2500)), 0.75);
    assert_eq!(osd.slider_shown(&audio(50, false), start + Duration::from_millis(2530)), 0.5);
    osd.pointer_press(card_x_for_slider(0.4), 28.0, &audio(50, false), start + Duration::from_millis(3000));
    let cancel = osd.pointer_cancel();
    assert_eq!(cancel.slider_delta, -1);
    assert!(!osd.is_dragging());
}

#[test]
fn icon_click_wheel_and_wave_timing_match_qml() {
    let t0 = Instant::now();
    let start = t0 + Duration::from_millis(1500);
    let mut osd = shown_osd(t0);
    assert_eq!(osd.hit_at(30.0, 28.0), Some(VolumeHit::Icon));
    assert_eq!(osd.hit_at(card_x_for_slider(0.5), 28.0), Some(VolumeHit::Slider));
    assert_eq!(osd.hit_at(350.0, 28.0), None);
    assert!(!osd.pointer_press(30.0, 28.0, &audio(50, false), start).toggle_mute);
    assert!(osd.pointer_release(30.0, 28.0, &audio(50, false), start).toggle_mute);
    let no_click = osd.pointer_press(30.0, 28.0, &audio(50, false), start);
    assert!(!no_click.toggle_mute);
    assert!(!osd.pointer_release(90.0, 28.0, &audio(50, false), start).toggle_mute);
    let out = osd.wheel(true, &audio(50, false), start);
    assert_eq!(out.set_volume, Some(54));
    let out = osd.wheel(true, &audio(50, false), start);
    assert_eq!(out.set_volume, Some(58));
    let mut wave = shown_osd(t0);
    let change = start + Duration::from_millis(100);
    wave.on_audio(change, &audio(50, false), &audio(60, false), false, false, 0);
    assert!(wave.wave_amount(change + Duration::from_millis(180)) > 0.99);
    assert!(wave.wave_amount(change + Duration::from_millis(420)) > 0.99);
    assert!(wave.wave_amount(change + Duration::from_millis(600)) < 0.01);
    assert!(!wave.animating(change + Duration::from_millis(700)));
}
```

- [ ] **Step 2: Run the tests and verify they fail**

Run the test command with filter `bar::volume_osd::tests`.
Expected: compile failure for missing slider types and methods.

- [ ] **Step 3: Implement the slider state and commands**

Implement card-local hit regions: icon `(14..50, 10..46)`, slider `(64..306, 10..46)`, label none. Geometry uses `snap(v, s) = (v * s).round() / s` and `even(v, s) = ((v * s / 2.0).round() * 2.0) / s` (the local `Pixel.even` formula is `Math.round(v * d / 2) * 2 / d`): track height `even(36/6)`, handle width `even(36/9)`, handle height `even(36/2)`, gap `snap(36/6)`. Handle x is `snap(clamp(visual, 0, 1) * width - handle_width / 2)`, fill `max(0, handle_x - gap)`, remaining x `handle_x + handle_width + gap`, remaining opacity `clamp(width - remaining_x, 0, 16) / 16`.

Maintain `dragging`, `drag_value`, `held`, `held_value`, `hold_until`, `ready`, `pressed_icon`, `waving`, `wave_hold_until`, wave amount animation, wave phase clock, and visual value animation. Clamped value is `max(0, vol) / 100` clamped to 0..1. Shown value is dragging value, else held value, else clamped. Always update slider state from `next` at the start of `on_audio`, before trigger gates. Snapping without animation while `ready == false` matches initial `CSlider` binding. External audio updates clear held when `abs(clamped - held_value) <= 0.01`; animate visual over 500 ms with curve `[0.38, 1.21, 0.22, 1.0, 1.0, 1.0]` when not dragging (retarget from current evaluated value); pulse only when ready, not dragging, and shown value changed. Hold expiry at 2500 ms sets held false; if shown changes it pulses unless dragging. While dragging, visual is the drag value directly (no animation).

Wave behavior mirrors `WavyLine`/`CSlider`: `pulse(now)` sets waving true and sets `wave_hold_until = now + 420 ms`; amount animates to 1 with 180 ms OutCubic. When the 420 ms timer expires (measured from the pulse start, so amount rises 0-180 ms, stays at 1 until 420 ms, then falls 420-600 ms), waving becomes false and amount animates to 0 with 180 ms OutCubic from its current value; when amount <= 0.005 the phase stops and resets to 0. While amount > 0.005 the phase loops linearly over 1400 ms. Slider press starts the wave raised with no hold deadline (`waving = true`, `wave_hold_until = None`) and stops the hold timer; release, cancel, wheel, and external shown changes call `pulse`. `mark_ready` sets ready true after the first surface draw; teardown resets ready false, clears drag/hold/wave state, resets color animation seeding, and snaps visual to current shown. `wave_amount(now)` and `animating(now)` evaluate the hold expiry and fall analytically from `now`.

Pointer press inside icon sets `pressed_icon = true`; release inside icon returns `toggle_mute = true` and clears pressed state; any release/leave/cancel clears `pressed_icon`. Press inside slider sets drag value from slider-local x, clears held and hold deadline, sets dragging, sets `slider_delta = 1` and `set_volume = round(drag * 100)`, restarts hide timer, and starts the raised drag wave. Motion while dragging updates drag value, sends `set_volume = round(drag * 100)`, and restarts hide timer (matching `onUserSet`). Release while dragging sets held when `abs(clamped - drag) > 0.01` with `held_value = drag` and 2500 ms deadline, otherwise clears held; ends drag, sends `slider_delta = -1`, and pulses. Cancel while dragging clears drag/held and hold deadline, sends `slider_delta = -1`, and pulses; cancel with no drag only clears `pressed_icon`. Wheel uses `0.04` step; base is held value if held, else drag value if dragging, else clamped; sets held value and restarts 2500 ms hold, emits `set_volume = round(next * 100)`, restarts hide timer, and pulses. `outcome_messages` emits `ui.control.sliderDrags` with `{"delta": n}` before `audio.setVol` with `{"value": pct}`, plus `audio.toggleMute` when set. Clamp set_volume percentage to 0..100 after rounding.

- [ ] **Step 4: Run the tests and verify they pass**

Run the test command with filter `bar::volume_osd::tests`.
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add sharkshelld/src/bar/volume_osd.rs
git commit -m "add volume osd slider state and input"
```

---

### Task 4: Card Animation And Drawing

**Files:**
- Modify: `sharkshelld/src/bar/volume_osd.rs`
- Test: inline tests in `sharkshelld/src/bar/volume_osd.rs`

**Interfaces:**
- Consumes: Tasks 2-3, `Painter`, `Fonts`, `IconCache`, `Theme`, `AudioState`.
- Produces:
  - `VolumeOsd::card_rect(&self, surface_width: f32, surface_height: f32, now: Instant) -> (f32, f32, f32, f32)`
  - `VolumeOsd::card_opacity(&self, transparent: bool, now: Instant) -> f32`
  - `VolumeOsd::card_scale(&self, transparent: bool, now: Instant) -> f32`
  - `pub fn draw_volume_surface(audio: &AudioState, osd: &mut VolumeOsd, fonts: &Fonts, icons: &mut IconCache, theme: &Theme, surface_width: f32, surface_height: f32, scale: f32, now: Instant, reuse: Option<Pixmap>) -> Pixmap`
  - `draw_volume_surface` returns an RGBA tiny_skia pixmap of the full transparent surface with the card composited at its animated position, scale, and opacity.

- [ ] **Step 1: Write failing animation and drawing tests**

```rust
#[test]
fn card_motion_and_scale_follow_500ms_default_spatial() {
    let t0 = Instant::now();
    let start = t0 + Duration::from_millis(1500);
    let mut osd = VolumeOsd::new(t0);
    osd.on_audio(start, &audio(50, false), &audio(55, false), false, false, 0);
    assert_eq!(osd.card_rect(380.0, 200.0, start), (0.0, 220.0, 380.0, 56.0));
    osd.begin_enter(start);
    let (_x, y_start, _, _) = osd.card_rect(380.0, 200.0, start);
    assert!((y_start - 220.0).abs() < 0.01);
    assert_eq!(osd.card_opacity(false, start), 0.0);
    assert_eq!(osd.card_scale(false, start), 0.94);
    let (_x, y_mid, _, _) = osd.card_rect(380.0, 200.0, start + Duration::from_millis(250));
    assert!(y_mid < 220.0 && y_mid > 80.0);
    let (_x, y_end, _, _) = osd.card_rect(380.0, 200.0, start + Duration::from_millis(500));
    assert!((y_end - 80.0).abs() < 0.01);
    assert_eq!(osd.card_opacity(false, start + Duration::from_millis(500)), 1.0);
    assert_eq!(osd.card_scale(false, start + Duration::from_millis(500)), 1.0);
    assert_eq!(osd.card_opacity(true, start), 1.0);
    assert_eq!(osd.card_scale(true, start), 1.0);
}

#[test]
fn card_exit_runs_500ms_before_surfaces_destroy_at_520() {
    let t0 = Instant::now();
    let start = t0 + Duration::from_millis(1500);
    let mut osd = VolumeOsd::new(t0);
    osd.on_audio(start, &audio(50, false), &audio(55, false), false, false, 0);
    osd.begin_enter(start);
    let hide_at = start + Duration::from_millis(1800);
    assert!(osd.tick(hide_at).redraw);
    let (_, y0, _, _) = osd.card_rect(380.0, 200.0, hide_at);
    assert!((y0 - 80.0).abs() < 0.01);
    assert_eq!(osd.card_opacity(false, hide_at), 1.0);
    let (_, y_mid, _, _) = osd.card_rect(380.0, 200.0, hide_at + Duration::from_millis(250));
    assert!(y_mid > 80.0 && y_mid < 220.0);
    let (_, y_end, _, _) = osd.card_rect(380.0, 200.0, hide_at + Duration::from_millis(500));
    assert!((y_end - 220.0).abs() < 0.01);
    assert_eq!(osd.card_opacity(false, hide_at + Duration::from_millis(500)), 0.0);
    assert_eq!(osd.card_scale(false, hide_at + Duration::from_millis(500)), 0.94);
    assert!(osd.tick(hide_at + Duration::from_millis(520)).destroy_surfaces);
}

#[test]
fn muted_zero_volume_draws_error_circle_with_low_icon_and_animates_colors() {
    let t0 = Instant::now();
    let start = t0 + Duration::from_millis(1500);
    let fonts = Fonts::load();
    let mut icons = IconCache::new("sharkshell-material".to_string());
    let mut osd = VolumeOsd::new(t0);
    let unmuted = audio(50, false);
    osd.on_audio(start, &audio(49, false), &unmuted, false, false, 0);
    osd.begin_enter(start);
    osd.mark_ready();
    let theme = Theme::default();
    let at = start + Duration::from_millis(500);
    let old = draw_volume_surface(&unmuted, &mut osd, &fonts, &mut icons, &theme, 380.0, 200.0, 1.0, at, None);
    let p = old.pixel(17, 108).unwrap();
    assert_eq!((p.red(), p.green(), p.blue()), (0x4d, 0x4b, 0x4d));
    let changed = start + Duration::from_millis(501);
    let muted = audio(0, false);
    osd.on_audio(changed, &unmuted, &muted, false, false, 0);
    assert_eq!(muted.icon(), "audio-volume-low");
    let early = draw_volume_surface(&muted, &mut osd, &fonts, &mut icons, &theme, 380.0, 200.0, 1.0, changed, None);
    let p = early.pixel(17, 108).unwrap();
    assert_eq!((p.red(), p.green(), p.blue()), (0x4d, 0x4b, 0x4d));
    let done = changed + Duration::from_millis(150);
    let final_pix = draw_volume_surface(&muted, &mut osd, &fonts, &mut icons, &theme, 380.0, 200.0, 1.0, done, None);
    let p = final_pix.pixel(17, 108).unwrap();
    assert_eq!((p.red(), p.green(), p.blue()), (0x93, 0x00, 0x0a));
}
```

Add public accessors `card_opacity(&self, transparent: bool, now: Instant) -> f32` and `card_scale(&self, transparent: bool, now: Instant) -> f32` to `VolumeOsd`'s interface.

- [ ] **Step 2: Run the tests and verify they fail**

Run the test command with filter `bar::volume_osd::tests`.
Expected: compile failure for missing drawing/animation functions.

- [ ] **Step 3: Implement card animation and drawing**

Card layout: surface 380x200, card 380x56 centered horizontally, bottom margin 64 shown and `-(56 + 20)` hidden, so shown top is `y = 80` and hidden top is `y = 220`. Animate bottom margin with the 500 ms default spatial curve `[0.38, 1.21, 0.22, 1.0, 1.0, 1.0]`; animate opacity to 1/0 and scale to 1/0.94 with the same curve when not transparent, and return 1 for both opacity and scale when transparent. `card_rect` returns `(card_x, y, CARD_WIDTH, CARD_HEIGHT)` where `card_x = (surface_width - CARD_WIDTH) / 2.0`; it does not include the scale transform. Start open animation in `begin_enter` and on retrigger while visible; start exit values in `tick` at hide time. Every animation retarget starts from the current evaluated value at `now` (including retrigger during exit).

Draw the 380x56 card pixmap at device scale into a card-sized transparent pixmap using `Painter::new(card_pixmap, scale, fonts, icons)`: radius `theme.shape_extra_large()`, fill `surface_container` alpha replaced by `theme.surface_alpha()`, one-device-hairline border `theme.outline_variant_role` (`stroke_rrect` with `1.0 / scale`, matching card border `Pixel.hairline`; border color is not animated). Row geometry: icon circle `(14, 10, 36, 36)` radius `shape_extra_large`, icon center `(32, 28)` size 20; slider `(64, 10, 242, 36)`; label box `(320, 10, 40, 36)` right aligned at x 360, mid y 28, size 14. Muted is `audio.muted || audio.vol <= 0`. Circle uses `error_container` / `on_error_container` when muted and `secondary_container` / `on_secondary_container` otherwise; icon name is `audio.icon()` (drawn via `Painter::draw_material_icon` at 32,28 size 20). Label uses `on_surface_variant` when muted and `primary` otherwise; text is `max(0, round(slider_shown * 100))` using `Painter::text_width` to right-align at x 360. Card fill/circle/icon/label colors animate over 150 ms; slider fill/handle (`primary`) and remaining track (`secondary_container`) animate over 300 ms with curve `[0.34, 0.88, 0.34, 1.0, 1.0, 1.0]`; the wave stroke uses current `theme.primary` directly, matching `WavyLine` having no color animation. Seed color animation state to current targets on the first draw after teardown/creation (no animation from stale colors), store color animation targets in `VolumeOsd`, and advance/evaluate them in `draw_volume_surface` using `now`.

Draw the slider using Task 3 geometry: remaining track clipped to its horizontal region and drawn as pill with `secondary_container` alpha multiplied by `remaining_opacity`; fill uses pill `primary` when `wave_amount < 0.01`, otherwise a wavy polyline using the `WavyLine` point formula with frequency 5, phase 0..1, `fullLength = slider width`, amplitude `wave_amount * 2.2`, step `clamp((end - pad)/40, 2, 4)`, pad `track_h/2`, round caps, stroke width track_h, centered vertically; handle pill at handle_x. Composite the card pixmap onto the transparent full-surface pixmap using `tiny_skia` transform scaled around the card bottom center (`scale` from `card_scale`, translate to card top-left + bottom-center) and `PixmapPaint.opacity = card_opacity`; reuse the passed surface pixmap when dimensions match and fill it transparent before compositing.

- [ ] **Step 4: Run the tests and verify they pass**

Run the test command with filter `bar::volume_osd::tests`.
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add sharkshelld/src/bar/volume_osd.rs
git commit -m "draw and animate the volume osd card"
```

---

### Task 5: Wayland Surfaces, Audio Triggering, And Sound

**Files:**
- Modify: `sharkshelld/src/bar/volume_osd.rs` (add `pub const VOLUME_SOUND_SCRIPT: &str` and test)
- Modify: `sharkshelld/src/bar/mod.rs`
- Test: inline test for sound script in `sharkshelld/src/bar/volume_osd.rs`

**Interfaces:**
- Consumes: Tasks 1-4 module API; existing `App`, `SurfaceBuffers`, `SlotPool`, `ScaleState`, blur/input patterns, `send_daemon`, `AudioState`, `spawn_reap`.
- Produces:
  - `pub const VOLUME_SOUND_SCRIPT: &str`
  - `App` fields: `volume_osd: VolumeOsd`, `volume_surfaces: Vec<VolumeSurface>`
  - `struct VolumeSurface { output: wl_output::WlOutput, layer: LayerSurface, background: Option<ExtBackgroundEffectSurfaceV1>, blur_applied: bool, blur_rect: Option<(i32, i32, i32, i32)>, pool: SlotPool, buffers: SurfaceBuffers, scratch: Option<Pixmap>, width: u32, height: u32, scale: ScaleState, configured: bool, pending: bool, hover: Option<VolumeHit>, pointer: (f32, f32), applied_input: Option<(bool, i32, i32, i32, i32, u32, u32)> }`
  - `App::ensure_volume_surfaces(&mut self, qh: &QueueHandle<App>)`
  - `App::redraw_volume_surfaces(&mut self)` / `App::redraw_volume_surface(&mut self, index: usize) -> bool`
  - `App::update_volume_blur(&mut self, index: usize, rect: Option<(i32, i32, i32, i32)>)`
  - `App::apply_volume_outcome(&mut self, qh: &QueueHandle<App>, outcome: VolumeOutcome)`
  - `App::tick(&mut self, qh: &QueueHandle<App>) -> Duration` (update the single call site to `timeout = app.tick(&qh);`)
  - `fn spawn_volume_sound()`

- [ ] **Step 1: Add a failing sound-script test**

```rust
#[test]
fn volume_sound_script_matches_qml_lookup() {
    assert!(VOLUME_SOUND_SCRIPT.contains("sounds/freedesktop/stereo/audio-volume-change.oga"));
    assert!(VOLUME_SOUND_SCRIPT.contains("XDG_DATA_DIRS"));
    assert!(VOLUME_SOUND_SCRIPT.contains("pw-play"));
    assert!(VOLUME_SOUND_SCRIPT.contains("paplay"));
}
```

- [ ] **Step 2: Run the test and verify it fails**

Run the test command with filter `bar::volume_osd::tests::volume_sound_script_matches_qml_lookup`.
Expected: compile failure for missing `VOLUME_SOUND_SCRIPT`.

- [ ] **Step 3: Wire surfaces, audio events, ticking, and sound**

Add `VOLUME_SOUND_SCRIPT` mirroring the shell string in `Env.playVolumeSound` verbatim: `d="$XDG_DATA_DIRS:/usr/share:/usr/local/share:/run/current-system/sw/share"; oifs="$IFS"; IFS=':'; for x in $d; do p="$x/sounds/freedesktop/stereo/audio-volume-change.oga"; if [ -f "$p" ]; then if command -v pw-play >/dev/null 2>&1; then exec pw-play "$p" 2>/dev/null; fi; if command -v paplay >/dev/null 2>&1; then exec paplay "$p" 2>/dev/null; fi; fi; done; IFS="$oifs"`. `spawn_volume_sound` runs `Command::new("sh").args(["-c", VOLUME_SOUND_SCRIPT])` with `Stdio::null()` for all three descriptors through `spawn_reap`, so UI never blocks. Add `VolumeSurface` and App fields initialized in `App::new` with `volume_osd: VolumeOsd::new(Instant::now())` and `volume_surfaces: Vec::new()`.

In `AppEvent::Audio`, when `self.audio != audio`, clone the previous audio, update `self.audio`, compute `now = Instant::now()`, call `on_audio(now, &prev, &audio, self.state.locked, self.state.ui.control_open, self.state.control_slider_drags)`, and call `apply_volume_outcome(qh, outcome)`; then run existing `update_vis_wanted` and `redraw_all`.

`apply_volume_outcome` order: (1) if `slider_delta != 0`, optimistically adjust local `self.state.control_slider_drags = (self.state.control_slider_drags + outcome.slider_delta).max(0)` so drag sound suppression does not race the daemon `ui_state` round trip; (2) send each `outcome_messages(&outcome)` entry through `send_daemon`; (3) if `play_sound`, call `spawn_volume_sound()`; (4) if `show_surfaces`, call `ensure_volume_surfaces(qh)`, then if `self.volume_osd.enter_pending()` and at least one volume surface is already configured, call `self.volume_osd.begin_enter(Instant::now())` and force redraw; (5) if `destroy_surfaces`, clear `self.volume_surfaces` and reset cursor default; (6) if `redraw`, call `redraw_volume_surfaces()`. Messages emitted are `{"op":"ui.control.sliderDrags","delta": n}`, `{"op":"audio.setVol","value": pct}`, and `{"op":"audio.toggleMute"}`; daemon handles these existing ops and broadcasts updated audio/ui state.

`ensure_volume_surfaces` clones outputs from `output_state.outputs()` first to avoid borrow conflicts, then for each output with `output_state.info(&output)` present and no existing volume surface: create wl surface and `create_scale_state(&surface, qh, output_scale)`, get background effect, create layer surface with `Layer::Overlay`, namespace `Some("quickshell-modal")`, output, then set `Anchor::BOTTOM` (only bottom, so the compositor horizontally centers it), `KeyboardInteractivity::None`, `exclusive_zone(-1)`, `set_size(380, 200)`, no margins, commit. Create `SlotPool::new(256, &self.shm)` with `let Ok(...) else { continue; }`, `SurfaceBuffers::new()`, scratch None, width/height 0, configured/pending false, blur false/None, hover None, pointer (-1.0,-1.0), applied_input None. `ensure_volume_surfaces` is only called on trigger; it must not create surfaces for outputs that disappeared.

`update_volume_blur(index, rect)` mirrors `update_settings_blur`: check background effect Blur capability; want = supported && rect.is_some(); skip if `blur_applied == want && blur_rect == rect`; clone surface background; if want create `Region`, add rect if w/h > 0, set blur region; else set None; update surface `blur_applied`/`blur_rect`.

`redraw_volume_surface(index)` returns bool: skip unconfigured/zero-size; compute `now`, `scale = surface.scale.render_scale()`, `px_w/px_h`; acquire buffer, on failure set `surface.pending = true` and return false; take surface `scratch` reuse; draw with `draw_volume_surface(&self.audio, &mut self.volume_osd, &self.fonts, &mut self.icons, &self.state.theme, surface logical width, surface logical height, scale, now, reuse)`; keep the returned pixmap as new scratch; copy RGBA to BGRA shm bytes like other surfaces; update viewport destination/buffer scale exactly like settings/clock; compute `card_rect = volume_osd.card_rect(logical_w, logical_h, now)`; input region = empty region when `!visible(now)`, otherwise the rounded unscaled card rect clipped to surface; always call `wl.set_input_region(Some(region.wl_region()))` (never `None`, which means infinite) and cache with `applied_input` key including visibility and surface size so changes reapply; blur rect = when `theme.transparent && volume_osd.visible(now)`, rounded `(card_x+1, card_y+1, card_w-2, card_h-2)` else None, pass to `update_volume_blur`; full-buffer `damage_buffer(0,0,px_w,px_h)`; attach buffer and commit; on success set `pending=false`, store scratch, call `volume_osd.mark_ready()` (idempotent; makes first draw ready), return true. Reset `pending` false when surface destroyed. Do not write our own hover visuals; cursor is the only hover effect.

In `LayerShellHandler::configure`, add a volume-surface branch before menu/bar: find matching index by layer surface; read output info scale; default width/height `380/200` when configure new_size is zero; set `scale.set_output_scale(output_scale)`, width, height, configured true; if `volume_osd.enter_pending()` call `begin_enter(Instant::now())`; redraw that surface (which marks ready and draws). In `OutputHandler::update_output`, for each matching volume surface call `scale.set_output_scale(info.scale_factor)` and set `changed = true` when it changes; include `redraw_volume_surfaces()` in the `if changed` redraw block. In `fractional_scale_changed`, call `redraw_volume_surfaces()` when surfaces exist. In `BackgroundEffectHandler::update_capabilities`, call `redraw_volume_surfaces()` when surfaces exist. In `AppEvent::Daemon`, after `state_changed` handling and icon clear, if `!self.volume_surfaces.is_empty() && (state_changed || is_theme)`, call `redraw_volume_surfaces()` so theme, transparency, corner, and icon-theme changes repaint immediately.

In `App::tick` (now taking `qh`): compute `let mut outcome = self.volume_osd.tick(now);` and if `self.volume_osd.animating(now)` set `outcome.redraw = true`; call `apply_volume_outcome(qh, outcome)`. Then for each volume surface with `pending`, retry `redraw_volume_surface(i)`. Track `volume_active = self.volume_osd.animating(now) || self.volume_surfaces.iter().any(|s| s.pending)`; if true cap loop delay with `frame_delay()`. If `next_deadline(now)` is Some, cap delay with `deadline.saturating_duration_since(now).max(Duration::from_millis(1))` whenever surfaces exist or `visible(now) || enter_pending()` so hide/exit/hold timers wake even when idle. While shown idle the app still redraws only when needed; phase animation keeps `animating` true while wave visible. Remove matching volume surfaces in `OutputHandler::output_destroyed` and `LayerShellHandler::closed`; do not set `self.exit` based on volume surfaces; if the vector becomes empty set cursor default. When `VolumeOsd` teardown completes via tick, surfaces cleared and OSD state reset as in Task 2/3.

- [ ] **Step 4: Run the full Rust test suite and verify it passes**

Run the full test command without filter.
Expected: all tests pass; no warnings introduced.

- [ ] **Step 5: Commit**

```bash
git add sharkshelld/src/bar/volume_osd.rs sharkshelld/src/bar/mod.rs
git commit -m "wire native volume osd surfaces"
```

---

### Task 6: Volume OSD Pointer And Wheel Input

**Files:**
- Modify: `sharkshelld/src/bar/mod.rs`
- Test: existing `bar::volume_osd::tests` from Tasks 2-4

**Interfaces:**
- Consumes: `VolumeOsd::{hit_at, pointer_press, pointer_motion, pointer_release, pointer_cancel, wheel, is_dragging}`, `VolumeSurface`, `apply_volume_outcome`, `card_rect`.
- Produces: `App::handle_volume_pointer(&mut self, conn: &Connection, event: &PointerEvent)` and VolumeSurface route in `PointerHandler::pointer_frame`.

- [ ] **Step 1: Verify slider input tests are present and passing**

Run the test command with filter `bar::volume_osd::tests`.
Expected: PASS for pointer, cancel, wheel, and wave tests.

- [ ] **Step 2: Add pointer routing and card-local conversion**

In `PointerHandler::pointer_frame`, before bar surfaces, check whether `event.surface` matches a `volume_surfaces` layer surface and call `handle_volume_pointer`. In that handler convert `(x, y)` to card-local coordinates using the surface size and `volume_osd.card_rect(...)` at `Instant::now()`. Enter/Motion: update surface pointer and hover from `hit_at` when inside the card; if dragging, call `pointer_motion` with card-local x; apply outcome; set cursor to `CursorIcon::Pointer` when hovered or dragging, otherwise default, forcing on Enter. Leave: call `pointer_cancel`, clear hover/pointer, apply outcome, redraw if needed, set default cursor. Press with button 272: if inside card call `pointer_press`; apply outcome. Release with button 272: call `pointer_release` using card-local coordinates even outside the card; apply outcome. Axis vertical: reuse existing sign extraction (`up = v < 0`); when inside the card and slider hit, call `wheel(up, &self.audio, now)` and apply outcome. Ignore non-vertical axis.

- [ ] **Step 3: Run the full Rust test suite**

Run the full test command without filter.
Expected: PASS.

- [ ] **Step 4: Verify manual interaction checklist in code review**

Confirm press/move/release/cancel preserve drag delta symmetry, hover cursor changes only on icon/slider, wheel affects only slider region, and outcome messages send drag delta before volume set.

- [ ] **Step 5: Commit**

```bash
git add sharkshelld/src/bar/mod.rs
git commit -m "handle volume osd pointer and wheel input"
```

---

### Task 7: Remove QML Desktop Volume OSD And Final Verification

**Files:**
- Modify: `config/shell.qml` (remove desktop `VolumeOSD` component and its `Variants` usage only)
- Keep: `config/modules/VolumeCard.qml` and `config/modules/Lock.qml` unchanged

**Interfaces:**
- Consumes: completed native volume OSD.
- Produces: QML shell with no desktop volume OSD; lock screen still uses `VolumeCard`.

- [ ] **Step 1: Remove only the desktop QML OSD**

Delete the `Variants { model: Quickshell.screens ... VolumeOSD ... }` block and the `component VolumeOSD: Scope { ... }` block from `config/shell.qml`. Leave `VolumeCard.qml`, `Lock.qml`, and every other overlay untouched.

- [ ] **Step 2: Verify no desktop QML references remain**

Run: `rg -n "VolumeOSD" config`
Expected: no matches.
Run: `rg -n "VolumeCard" config`
Expected: matches only in `config/modules/Lock.qml` and the definition in `config/modules/VolumeCard.qml`.

- [ ] **Step 3: Run the full Rust test suite**

Run the full test command without filter.
Expected: all tests pass.

- [ ] **Step 4: Build the Rust daemon and QML package**

Run: `nix build --no-link .#sharkshelld`
Expected: success.
Run: `nix build --no-link .#sharkshell-config`
Expected: success.

- [ ] **Step 5: Commit**

```bash
git add config/shell.qml
git commit -m "remove qml desktop volume osd"
```
