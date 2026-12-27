# Rust Volume OSD Design

## Goal

Replace the desktop volume popup from `config/shell.qml` with a native `sharkshelld` overlay that matches the current QML behavior and appearance 1:1, then remove the QML desktop volume OSD. The lock-screen volume card stays untouched for now and will be handled during the future lock-screen rewrite.

## Scope

- Port only the normal desktop `VolumeOSD` and its use of `VolumeCard.qml`.
- Remove `VolumeOSD` and its per-screen `Variants` block from `config/shell.qml`.
- Keep `config/modules/VolumeCard.qml` and its use in `config/modules/Lock.qml` until the lock screen is rewritten.
- Do not change the settings menu slider, clock menu, control center, lock screen, or daemon audio protocol.

## Approaches

1. **Dedicated volume OSD module and on-demand surfaces — chosen.**
   Add a self-contained native volume OSD with its own state, drawing, input, and per-output layer surfaces. Surfaces are created only after the popup is triggered and removed after the exit window, matching the QML loader. Slider drawing is tuned separately for the 36 px volume slider.
2. **Shared overlay/slider refactor first.**
   Extract common overlay lifecycle and slider drawing from settings and clock before adding volume. Less duplication later, but touches working overlays and makes the port much larger. Rejected to keep the change isolated.

## What Exists

- `config/modules/VolumeCard.qml` contains the exact card look and interaction.
- `config/shell.qml` owns `VolumeOSD`: arming, triggers, sound, loader lifetime, and the 380x200 bottom layer surface.
- `sharkshelld/src/bar/model.rs` already tracks audio volume, mute, icon selection, theme roles, control-center state, and lock state.
- `sharkshelld/src/bar/mod.rs` already owns layer surfaces, blur regions, input regions, fractional scaling, pointer/axis input, and animation ticks.
- `sharkshelld/src/bar/settings_menu.rs` has a wavy slider implementation for the settings dimensions.
- Volume sound playback is currently QML-only in `config/utils/Env.qml`.

## Behavior To Match

### Triggering and lifetime

- Arm the trigger 1500 ms after the shell starts.
- Trigger when audio volume or mute changes. Ignore changes that only affect stream presence.
- Do not show or play a sound while armed is false, locked is true, or control center is open.
- Trigger on every monitor.
- Show card and restart the 1800 ms hide timer. Slider user changes also restart the hide timer.
- On hide, run the 520 ms exit transition while keeping the card visible, then remove the surface.
- If triggered during the exit transition, cancel exit and show again on the existing surface.
- Create surfaces on trigger, pending configuration before starting the open transition, and destroy them 520 ms after hide starts.

### Surface and card

- One 380x200 logical overlay surface per output, anchored to the bottom edge, no exclusive zone, transparent background, overlay layer, namespace `quickshell-modal`, no keyboard focus.
- Input region and blur region cover only the card. Blur is active only when transparent mode is on and the card is visible, inset by 1 logical pixel with card radius minus 1.
- Card is 380x56 logical pixels, horizontally centered, bottom margin 64 when shown and `-(height + 20)` when hidden. Transform origin is the bottom edge.
- Card radius is `shapeExtraLarge`; fill is `surfaceContainer` at `surfaceAlpha`; border is one device hairline of `outlineVariant`.
- When transparent mode is enabled, opacity and scale stay at 1; bottom margin and color animations still run. Otherwise opacity and scale animate between 1 and 0.94 with the default spatial animation, and bottom margin uses the same animation.

### Layout and visuals

- Row fills the card with left margin 14, right margin 20, spacing 14.
- Icon circle: 36x36, radius `shapeExtraLarge`, horizontally and vertically centered icon size 20.
- Muted means `audioMuted || volume <= 0`.
- Muted circle uses `errorContainer` and `onErrorContainer`; otherwise `secondaryContainer` and `onSecondaryContainer`.
- Icon name uses the existing audio icon mapping, so a non-muted zero-volume state still uses the low-volume icon on the muted-colored circle.
- Slider fills remaining width, height 36. Its visual geometry follows `CSlider` for height 36: track 6, handle 4x18, gap 6, snapped to device pixels, full pill radius.
- Slider fill and handle use `primary`; remaining track uses `secondaryContainer` with the QML remaining-edge opacity fade over 16 logical pixels.
- Slider value uses live drag value while dragging, held value after external/value settling, otherwise the clamped audio volume (negative volume maps to 0). Visual value animates over 500 ms with the default spatial curve when not dragging. Hold clears after 2500 ms or when the real volume settles within 0.01 of the held value.
- Wavy fill uses the QML wave when wavy is active: 180 ms in, 420 ms hold, 180 ms out, 1400 ms linear phase loop, frequency 5, amplitude up to 2.2, round stroke caps, and visible only while wave amount is at least 0.01.
- Slider pulses when its shown value changes after the initial ready frame and not while dragging. Dragging starts the wave and stops the hold timer. Press, move, release, cancel, and wheel behavior follow `CSlider`.
- Slider drags send `ui.control.sliderDrags` deltas +1 on press and -1 on release/cancel, matching `CSlider`.
- Slider user changes send `audio.setVol` with rounded/clamped integer percentage.
- Icon circle click sends `audio.toggleMute`.
- Percentage label is 40 logical pixels wide, right-aligned and vertically centered, 14 px medium font with tabular numerals, showing `max(0, round(sliderShown * 100))`.
- Label color is `onSurfaceVariant` when muted, otherwise `primary`; color transitions use 150 ms animations matching the card.
- Pointer cursor is pointing-hand over the icon and slider.

### Sound

- Play the same `audio-volume-change.oga` lookup as `Env.playVolumeSound` using `pw-play` or `paplay` through a detached shell.
- Debounce sound playback by 150 ms.
- Play on a successful trigger only when control slider drags are zero.

## Implementation Shape

- Add `sharkshelld/src/bar/volume_osd.rs` for timers, slider state, animations, layout, hit testing, drawing, and surface outcome handling.
- Add `control_slider_drags` to the native UI state parsed from the daemon `ui_state` message.
- Add missing theme roles `error_container` and `on_error_container` to `Theme` and theme parsing.
- Add per-output volume surface state and one shared OSD state to `App` in `mod.rs`, following existing surface, configure, scale, blur, input, redraw, damage, and tick patterns.
- On `AppEvent::Audio`, compare previous volume and mute; trigger the OSD on actual volume or mute changes after applying the new state.
- Wire pointer motion, button, axis, leave, configure, output scale, and surface close handling for volume surfaces.
- Add tests for trigger gates, timers, slider state, wave transitions, and percentage rounding where they do not require Wayland.

## Non-Goals

- No lock-screen changes.
- No shared overlay or slider refactor.
- No daemon protocol changes beyond consuming the existing slider-drag count.
- No new shader commands.
- No visual changes to other surfaces.

## Constraints

- No code comments.
- Preserve unrelated working-tree changes.
- Keep reads scoped and compile after each slice.
- Match QML geometry, colors, motion, timing, and input behavior exactly at logical scale, including fractional scaling snapping.
