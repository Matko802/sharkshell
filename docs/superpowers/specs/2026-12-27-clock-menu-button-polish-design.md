# Clock Menu Button Polish Design

## Intent

Make the native Rust clock menu feel like the old QML menu: responsive buttons with press ripples and hover fades, correct Stay Awake and Do Not Disturb icons, and no click delay.

## Scope

- Add press ripple and hover animation to clock menu buttons: top-right DND, Stay Awake, Settings, tabs, calendar prev/next/title, notification Clear All, and media transport controls.
- Use `do-not-disturb-on` for the DND button, matching quick settings.
- Give top toggles the quick-settings active look: primary background with on-primary icon when enabled.
- Load the bundled outlined Material icon font for `coffee-off`; keep filled `coffee` for active Stay Awake.
- Update button state locally on click before sending to the daemon, then let daemon snapshots reconcile.

## Approaches

- Chosen: copy the existing settings-menu ripple state and evaluation into `clock_menu.rs` and apply it per button. Surgical, matches existing animation behavior, does not risk the settings menu.
- Rejected: extracting a shared ripple module. Cleaner, but touches working settings code for a small feature.
- Rejected: hover/press tints only. Less code, but does not match the QML ripple feel.

## Constraints

- No code comments.
- Reuse existing painter helpers; do not add GPU shader command kinds.
- Update `sharkshelld.nix` so the outlined font is available in the packaged build.
- Keep the settings menu unchanged.
