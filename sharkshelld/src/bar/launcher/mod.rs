pub mod render;
pub mod state;

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use smithay_client_toolkit::seat::keyboard::Keysym;

use render::{LauncherHit, LauncherLayout};
use state::{HoldSource, LauncherAction, LauncherState, TickOutcome};

pub const CARD_ANIM_MS: u64 = 500;
const CARD_ANIM_CURVE: [f32; 6] = [0.38, 1.21, 0.22, 1.0, 1.0, 1.0];

#[derive(Clone, Copy, Debug)]
pub struct CardAnim {
    pub from: f32,
    pub to: f32,
    pub start: Instant,
    pub duration: Duration,
}

impl CardAnim {
    pub fn new(from: f32, to: f32, start: Instant, duration: Duration) -> Self {
        CardAnim {
            from,
            to,
            start,
            duration,
        }
    }

    pub fn eval(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let progress = elapsed / self.duration.as_secs_f32();
        if progress <= 0.0 {
            return self.from;
        }
        if progress >= 1.0 {
            return self.to;
        }
        let mut lo = 0.0_f32;
        let mut hi = 1.0_f32;
        for _ in 0..24 {
            let t = (lo + hi) * 0.5;
            let mt = 1.0 - t;
            let x = 3.0 * mt * mt * t * CARD_ANIM_CURVE[0]
                + 3.0 * mt * t * t * CARD_ANIM_CURVE[2]
                + t * t * t * CARD_ANIM_CURVE[4];
            if x < progress {
                lo = t;
            } else {
                hi = t;
            }
        }
        let t = (lo + hi) * 0.5;
        let mt = 1.0 - t;
        let eased = 3.0 * mt * mt * t * CARD_ANIM_CURVE[1]
            + 3.0 * mt * t * t * CARD_ANIM_CURVE[3]
            + t * t * t * CARD_ANIM_CURVE[5];
        self.from + (self.to - self.from) * eased
    }

    pub fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.duration
            && (self.to - self.from).abs() > 0.0001
    }

    pub fn finished(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.duration
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LauncherCommand {
    Search(String),
    TogglePin(String),
    Close,
    ForceClose,
    Launch(String),
    Run(String),
}

impl LauncherCommand {
    pub fn message(&self) -> Value {
        match self {
            LauncherCommand::Search(query) => json!({"op": "launcher.search", "query": query}),
            LauncherCommand::TogglePin(id) => json!({"op": "launcher.togglePin", "id": id}),
            LauncherCommand::Close => json!({"op": "ui.launcher.close"}),
            LauncherCommand::ForceClose => json!({"op": "ui.launcher.forceClose"}),
            LauncherCommand::Launch(id) => json!({"op": "launcher.launch", "id": id}),
            LauncherCommand::Run(command) => json!({"op": "launcher.run", "command": command}),
        }
    }
}

pub fn tick_commands(outcome: &TickOutcome) -> Vec<LauncherCommand> {
    let mut commands = Vec::new();
    if let Some(query) = outcome.search.as_ref() {
        commands.push(LauncherCommand::Search(query.clone()));
    }
    if let Some(id) = outcome.toggle_pin.as_ref() {
        commands.push(LauncherCommand::TogglePin(id.clone()));
    }
    commands
}

pub fn action_commands(action: &LauncherAction) -> Vec<LauncherCommand> {
    match action {
        LauncherAction::Launch { id, .. } => {
            vec![LauncherCommand::ForceClose, LauncherCommand::Launch(id.clone())]
        }
        LauncherAction::RunCommand(command) => {
            vec![LauncherCommand::ForceClose, LauncherCommand::Run(command.clone())]
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyModifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub logo: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LauncherKey {
    Escape,
    Enter,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Left,
    Right,
    Backspace,
    Delete,
    SelectAll,
    Copy,
    Cut,
    Paste,
    Text(String),
    Ignored,
}

pub fn classify_key(
    keysym: Keysym,
    modifiers: KeyModifiers,
    utf8: Option<&str>,
) -> LauncherKey {
    if modifiers.ctrl {
        if keysym == Keysym::A {
            return LauncherKey::SelectAll;
        }
        if keysym == Keysym::C {
            return LauncherKey::Copy;
        }
        if keysym == Keysym::X {
            return LauncherKey::Cut;
        }
        if keysym == Keysym::V {
            return LauncherKey::Paste;
        }
        if keysym == Keysym::N {
            return LauncherKey::Down;
        }
        if keysym == Keysym::P {
            return LauncherKey::Up;
        }
        return LauncherKey::Ignored;
    }
    if modifiers.alt || modifiers.logo {
        return LauncherKey::Ignored;
    }
    if keysym == Keysym::Escape {
        return LauncherKey::Escape;
    }
    if keysym == Keysym::Return || keysym == Keysym::KP_Enter {
        return LauncherKey::Enter;
    }
    if keysym == Keysym::Up {
        return LauncherKey::Up;
    }
    if keysym == Keysym::Down {
        return LauncherKey::Down;
    }
    if keysym == Keysym::Page_Up || keysym == Keysym::KP_Page_Up {
        return LauncherKey::PageUp;
    }
    if keysym == Keysym::Page_Down || keysym == Keysym::KP_Page_Down {
        return LauncherKey::PageDown;
    }
    if keysym == Keysym::Home {
        return LauncherKey::Home;
    }
    if keysym == Keysym::End {
        return LauncherKey::End;
    }
    if keysym == Keysym::Left {
        return LauncherKey::Left;
    }
    if keysym == Keysym::Right {
        return LauncherKey::Right;
    }
    if keysym == Keysym::BackSpace {
        return LauncherKey::Backspace;
    }
    if keysym == Keysym::Delete {
        return LauncherKey::Delete;
    }
    if let Some(text) = utf8 {
        if text.chars().any(|ch| !ch.is_control()) {
            return LauncherKey::Text(text.to_string());
        }
    }
    LauncherKey::Ignored
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyOutcome {
    pub handled: bool,
    pub redraw: bool,
    pub commands: Vec<LauncherCommand>,
    pub clipboard_copy: Option<String>,
    pub clipboard_paste: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PointerOutcome {
    pub redraw: bool,
    pub commands: Vec<LauncherCommand>,
}

pub fn hit_uses_pointer(hit: LauncherHit) -> bool {
    matches!(hit, LauncherHit::Row(_) | LauncherHit::Command)
}

pub fn accept_clipboard_result(
    result_generation: u64,
    current_generation: u64,
    input_open: bool,
) -> bool {
    result_generation == current_generation && input_open
}

pub struct LauncherRuntime {
    pub state: LauncherState,
    pub card_offset: f32,
    pub card_anim: Option<CardAnim>,
    pub open_pending: bool,
    pub closing: bool,
}

impl Default for LauncherRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl LauncherRuntime {
    pub fn new() -> Self {
        LauncherRuntime {
            state: LauncherState::new(),
            card_offset: 1.0,
            card_anim: None,
            open_pending: false,
            closing: false,
        }
    }

    pub fn open_fresh(&mut self, now: Instant) {
        self.state.open_fresh(now);
        self.card_anim = None;
        self.card_offset = 1.0;
        self.open_pending = true;
        self.closing = false;
    }

    pub fn reset_for_close(&mut self, now: Instant) {
        self.state.open_fresh(now);
        self.state.begin_close();
        self.state.pending_open = false;
        self.card_anim = None;
        self.card_offset = 1.0;
        self.open_pending = false;
        self.closing = true;
    }

    pub fn reopen(&mut self, now: Instant, ready: bool) {
        let from = self.card_offset(now);
        self.state.open_fresh(now);
        self.closing = false;
        self.card_anim = None;
        if ready {
            self.state.pending_open = false;
            self.open_pending = false;
            self.card_offset = from;
            self.card_anim = Some(CardAnim::new(
                from,
                0.0,
                now,
                Duration::from_millis(CARD_ANIM_MS),
            ));
        } else {
            self.open_pending = true;
            self.card_offset = from;
        }
    }

    pub fn surface_ready(&mut self, now: Instant) {
        if self.open_pending {
            self.start_open(now);
        }
    }

    pub fn start_open(&mut self, now: Instant) {
        let from = self.card_offset(now);
        self.open_pending = false;
        self.closing = false;
        self.state.pending_open = false;
        self.state.closing = false;
        self.card_offset = from;
        self.card_anim = Some(CardAnim::new(
            from,
            0.0,
            now,
            Duration::from_millis(CARD_ANIM_MS),
        ));
    }

    pub fn request_close(&mut self, now: Instant) {
        if self.closing {
            return;
        }
        let from = self.card_offset(now);
        self.state.begin_close();
        self.open_pending = false;
        self.closing = true;
        self.card_offset = from;
        self.card_anim = Some(CardAnim::new(
            from,
            1.0,
            now,
            Duration::from_millis(CARD_ANIM_MS),
        ));
    }

    pub fn card_offset(&self, now: Instant) -> f32 {
        self.card_anim
            .as_ref()
            .map(|anim| anim.eval(now))
            .unwrap_or(self.card_offset)
    }

    pub fn card_animating(&self, now: Instant) -> bool {
        self.card_anim
            .as_ref()
            .map(|anim| anim.active(now))
            .unwrap_or(false)
    }

    pub fn close_anim_finished(&self, now: Instant) -> bool {
        self.card_anim
            .as_ref()
            .map(|anim| anim.finished(now))
            .unwrap_or(true)
    }

    #[cfg(test)]
    pub fn animating(&self, now: Instant) -> bool {
        self.open_pending
            || self.card_animating(now)
            || self.state.has_active_animation(now)
            || self.state.hold.as_ref().is_some_and(|hold| {
                !hold.fired
                    && matches!(hold.source, HoldSource::Kbd | HoldSource::Mouse)
            })
    }

    pub fn press_key(&mut self, key: LauncherKey, shift: bool, now: Instant) -> KeyOutcome {
        self.dispatch_key(key, shift, now, false)
    }

    pub fn repeat_key(&mut self, key: LauncherKey, shift: bool, now: Instant) -> KeyOutcome {
        self.dispatch_key(key, shift, now, true)
    }

    fn dispatch_key(
        &mut self,
        key: LauncherKey,
        shift: bool,
        now: Instant,
        repeat: bool,
    ) -> KeyOutcome {
        let mut outcome = KeyOutcome::default();
        if self.state.closing || key == LauncherKey::Ignored {
            return outcome;
        }
        if repeat
            && matches!(
                key,
                LauncherKey::Escape
                    | LauncherKey::Enter
                    | LauncherKey::SelectAll
                    | LauncherKey::Copy
                    | LauncherKey::Cut
                    | LauncherKey::Paste
            )
        {
            outcome.handled = true;
            return outcome;
        }
        match key {
            LauncherKey::Escape => {
                let had_hold = self.state.hold.is_some();
                self.state.cancel_hold();
                outcome.handled = true;
                outcome.redraw = had_hold;
                outcome.commands.push(LauncherCommand::Close);
            }
            LauncherKey::Enter => {
                let armed = self.state.press_enter(now);
                outcome.handled = armed;
                outcome.redraw = armed;
            }
            LauncherKey::Up => {
                outcome.handled = true;
                outcome.redraw = self.state.move_selection(-1, now);
            }
            LauncherKey::Down => {
                outcome.handled = true;
                outcome.redraw = self.state.move_selection(1, now);
            }
            LauncherKey::PageUp => {
                outcome.handled = true;
                outcome.redraw = self.state.move_page(-1, now);
            }
            LauncherKey::PageDown => {
                outcome.handled = true;
                outcome.redraw = self.state.move_page(1, now);
            }
            LauncherKey::Home => {
                outcome.handled = true;
                outcome.redraw = self.state.move_cursor_home(shift);
            }
            LauncherKey::End => {
                outcome.handled = true;
                outcome.redraw = self.state.move_cursor_end(shift);
            }
            LauncherKey::Left => {
                outcome.handled = true;
                outcome.redraw = self.state.move_cursor_left(shift);
            }
            LauncherKey::Right => {
                outcome.handled = true;
                outcome.redraw = self.state.move_cursor_right(shift);
            }
            LauncherKey::Backspace => {
                outcome.handled = true;
                outcome.redraw = self.state.backspace(now);
            }
            LauncherKey::Delete => {
                outcome.handled = true;
                outcome.redraw = self.state.delete(now);
            }
            LauncherKey::SelectAll => {
                let before = (self.state.editor.cursor, self.state.editor.anchor);
                self.state.select_all();
                outcome.handled = true;
                outcome.redraw = before != (self.state.editor.cursor, self.state.editor.anchor);
            }
            LauncherKey::Copy => {
                outcome.handled = true;
                outcome.clipboard_copy = self.state.copy_text();
            }
            LauncherKey::Cut => {
                outcome.handled = true;
                if let Some(text) = self.state.cut_text(now) {
                    outcome.clipboard_copy = Some(text);
                    outcome.redraw = true;
                }
            }
            LauncherKey::Paste => {
                outcome.handled = true;
                outcome.clipboard_paste = true;
            }
            LauncherKey::Text(text) => {
                let changed = self.state.insert_text(&text, now);
                outcome.handled = true;
                outcome.redraw = changed;
            }
            LauncherKey::Ignored => {}
        }
        outcome
    }

    pub fn release_enter(&mut self) -> KeyOutcome {
        let mut outcome = KeyOutcome::default();
        if self.state.closing {
            return outcome;
        }
        let had_hold = self.state.hold.is_some();
        if let Some(action) = self.state.release_enter() {
            outcome.commands = action_commands(&action);
        }
        outcome.handled = had_hold;
        outcome.redraw = had_hold;
        outcome
    }

    pub fn hover_hit(&mut self, hit: LauncherHit) -> bool {
        if self.closing || self.state.closing {
            return false;
        }
        let row = match hit {
            LauncherHit::Row(index) => Some(index),
            _ => None,
        };
        self.state.set_hover(row)
    }

    pub fn press_hit(&mut self, hit: LauncherHit, now: Instant) -> PointerOutcome {
        let mut outcome = PointerOutcome::default();
        if self.closing || self.state.closing {
            return outcome;
        }
        match hit {
            LauncherHit::OutsideCard => {
                outcome.commands.push(LauncherCommand::Close);
            }
            LauncherHit::Row(index) => {
                outcome.redraw = self.state.mouse_press(index, now);
            }
            LauncherHit::Command => {
                if let Some(action) = self.state.run_command_action() {
                    outcome.commands = action_commands(&action);
                }
            }
            LauncherHit::InsideCard | LauncherHit::Search => {}
        }
        outcome
    }

    pub fn release_hit(&mut self, hit: LauncherHit) -> PointerOutcome {
        let mut outcome = PointerOutcome::default();
        if self.closing || self.state.closing {
            return outcome;
        }
        let had_mouse = self
            .state
            .hold
            .as_ref()
            .is_some_and(|hold| hold.source == HoldSource::Mouse);
        let action = match hit {
            LauncherHit::Row(index) => self.state.mouse_release(index),
            _ => {
                self.state.cancel_mouse_hold();
                None
            }
        };
        if let Some(action) = action {
            outcome.commands = action_commands(&action);
        }
        outcome.redraw = had_mouse || !outcome.commands.is_empty();
        outcome
    }

    pub fn wheel_scroll(&mut self, delta_y: f32, now: Instant) -> bool {
        if self.closing || self.state.closing {
            return false;
        }
        self.state.wheel_scroll(delta_y, now)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LauncherBlur {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
}

pub fn launcher_blur(
    theme_transparent: bool,
    locked: bool,
    offset: f32,
    layout: &LauncherLayout,
    card_radius: f32,
) -> Option<LauncherBlur> {
    if !theme_transparent || locked || offset >= 1.0 {
        return None;
    }
    let rect = layout.blur_rect();
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return None;
    }
    Some(LauncherBlur {
        x: rect.x,
        y: rect.y,
        w: rect.w,
        h: rect.h,
        radius: (card_radius - 1.0).max(0.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bar::model::LauncherResult;
    use render::LauncherRect;
    use serde_json::json;
    use state::{KEYBOARD_HOLD_MS, MOUSE_HOLD_MS, SEARCH_DEBOUNCE_MS};

    fn base() -> Instant {
        Instant::now()
    }

    fn runtime_with_results(count: usize, now: Instant) -> LauncherRuntime {
        let mut runtime = LauncherRuntime::new();
        runtime.open_fresh(now);
        runtime.surface_ready(now);
        let results: Vec<LauncherResult> = (0..count)
            .map(|index| LauncherResult {
                id: format!("app{index}"),
                name: format!("App {index}"),
                icon: String::new(),
                exec_string: String::new(),
                positions: Vec::new(),
            })
            .collect();
        runtime.state.results_changed(&results, &[], now);
        runtime
            .state
            .cleanup_animations(now + Duration::from_millis(100));
        runtime
    }

    #[test]
    fn open_and_close_animation_offsets() {
        let now = base();
        let mut runtime = LauncherRuntime::new();
        assert_eq!(runtime.card_offset(now), 1.0);
        runtime.open_fresh(now);
        assert!(runtime.open_pending);
        assert_eq!(runtime.card_offset(now), 1.0);
        runtime.surface_ready(now);
        assert!(runtime.card_animating(now));
        let mid = runtime.card_offset(now + Duration::from_millis(250));
        assert!(mid < 1.0 && mid > -0.1, "mid offset {mid}");
        let end = now + Duration::from_millis(CARD_ANIM_MS);
        assert!((runtime.card_offset(end) - 0.0).abs() < 0.0001);
        assert!(!runtime.card_animating(end));
        runtime.request_close(end);
        assert!(runtime.closing);
        let mid = runtime.card_offset(end + Duration::from_millis(250));
        assert!(mid < 1.1 && mid > 0.0, "close mid offset {mid}");
        let done = end + Duration::from_millis(CARD_ANIM_MS);
        assert!((runtime.card_offset(done) - 1.0).abs() < 0.0001);
        assert!(runtime.close_anim_finished(done));
    }

    #[test]
    fn reopen_starts_from_current_offset_and_resets_state() {
        let now = base();
        let mut runtime = LauncherRuntime::new();
        runtime.open_fresh(now);
        runtime.surface_ready(now);
        runtime.state.insert_text("abc", now);
        runtime.state.selected = 3;
        let close_at = now + Duration::from_millis(200);
        runtime.request_close(close_at);
        let reopen_at = close_at + Duration::from_millis(120);
        let before = runtime.card_offset(reopen_at);
        runtime.reopen(reopen_at, true);
        assert!(!runtime.closing);
        assert!(runtime.state.query().is_empty());
        assert_eq!(runtime.state.selected, 0);
        assert_eq!(runtime.card_offset(reopen_at), before);
        let mid = runtime.card_offset(reopen_at + Duration::from_millis(100));
        assert!(mid < before);
        let done = reopen_at + Duration::from_millis(CARD_ANIM_MS);
        assert!((runtime.card_offset(done) - 0.0).abs() < 0.0001);
    }

    #[test]
    fn reset_for_close_is_hidden_and_finished_immediately() {
        let now = base();
        let mut runtime = LauncherRuntime::new();
        runtime.open_fresh(now);
        runtime.surface_ready(now);
        runtime.state.insert_text("query", now);
        runtime.reset_for_close(now);
        assert!(runtime.closing);
        assert!(!runtime.open_pending);
        assert!(runtime.state.closing);
        assert_eq!(runtime.card_offset(now), 1.0);
        assert!(runtime.close_anim_finished(now));
        assert!(!runtime.card_animating(now));
        assert!(runtime.state.query().is_empty());
    }

    #[test]
    fn blur_shape_requires_transparent_unlocked_visible_card() {
        let layout = LauncherLayout {
            card: LauncherRect::new(100.0, 50.0, 300.0, 100.0),
            ..Default::default()
        };
        let blur = launcher_blur(true, false, 0.0, &layout, 24.0).unwrap();
        assert_eq!(
            blur,
            LauncherBlur {
                x: 101.0,
                y: 51.0,
                w: 298.0,
                h: 98.0,
                radius: 23.0,
            }
        );
        assert!(launcher_blur(false, false, 0.0, &layout, 24.0).is_none());
        assert!(launcher_blur(true, true, 0.0, &layout, 24.0).is_none());
        assert!(launcher_blur(true, false, 1.0, &layout, 24.0).is_none());
        let empty = LauncherLayout::default();
        assert!(launcher_blur(true, false, 0.0, &empty, 24.0).is_none());
    }

    #[test]
    fn command_mapping_and_action_order() {
        assert_eq!(
            LauncherCommand::Search("abc".into()).message(),
            json!({"op": "launcher.search", "query": "abc"})
        );
        assert_eq!(
            LauncherCommand::TogglePin("app1".into()).message(),
            json!({"op": "launcher.togglePin", "id": "app1"})
        );
        assert_eq!(
            LauncherCommand::Close.message(),
            json!({"op": "ui.launcher.close"})
        );
        assert_eq!(
            LauncherCommand::ForceClose.message(),
            json!({"op": "ui.launcher.forceClose"})
        );
        assert_eq!(
            LauncherCommand::Launch("app2".into()).message(),
            json!({"op": "launcher.launch", "id": "app2"})
        );
        assert_eq!(
            LauncherCommand::Run("echo hi".into()).message(),
            json!({"op": "launcher.run", "command": "echo hi"})
        );
        assert_eq!(
            action_commands(&LauncherAction::Launch {
                index: 0,
                id: "app0".into(),
            }),
            vec![
                LauncherCommand::ForceClose,
                LauncherCommand::Launch("app0".into()),
            ]
        );
        assert_eq!(
            action_commands(&LauncherAction::RunCommand("echo hi".into())),
            vec![
                LauncherCommand::ForceClose,
                LauncherCommand::Run("echo hi".into()),
            ]
        );
        let outcome = TickOutcome {
            search: Some("term".into()),
            toggle_pin: Some("app3".into()),
            redraw: true,
            deadline: None,
        };
        assert_eq!(
            tick_commands(&outcome),
            vec![
                LauncherCommand::Search("term".into()),
                LauncherCommand::TogglePin("app3".into()),
            ]
        );
    }

    #[test]
    fn keyboard_enter_quick_launch_and_navigation() {
        let now = base();
        let mut runtime = runtime_with_results(3, now);
        let down = runtime.press_key(LauncherKey::Down, false, now);
        assert!(down.handled && down.redraw);
        assert_eq!(runtime.state.selected, 1);
        let up = runtime.press_key(LauncherKey::Up, false, now);
        assert!(up.redraw);
        assert_eq!(runtime.state.selected, 0);
        let page_down = runtime.press_key(LauncherKey::PageDown, false, now);
        assert!(page_down.handled);
        assert_eq!(runtime.state.selected, 2);
        runtime.press_key(LauncherKey::Up, false, now);
        assert_eq!(runtime.state.selected, 1);
        let press = runtime.press_key(LauncherKey::Enter, false, now);
        assert!(press.handled);
        assert!(press.commands.is_empty());
        let release = runtime.release_enter();
        assert_eq!(
            release.commands,
            vec![
                LauncherCommand::ForceClose,
                LauncherCommand::Launch("app1".into()),
            ]
        );
        assert!(runtime.state.hold.is_none());
    }

    #[test]
    fn keyboard_enter_hold_pins_without_launch() {
        let now = base();
        let mut runtime = runtime_with_results(2, now);
        let press = runtime.press_key(LauncherKey::Enter, false, now);
        assert!(press.handled);
        let early = runtime
            .state
            .tick(now + Duration::from_millis(KEYBOARD_HOLD_MS / 2));
        assert!(early.redraw);
        assert!(early.toggle_pin.is_none());
        assert_eq!(
            early.deadline,
            Some(now + Duration::from_millis(KEYBOARD_HOLD_MS))
        );
        let fired = runtime.state.tick(now + Duration::from_millis(KEYBOARD_HOLD_MS));
        assert_eq!(fired.toggle_pin.as_deref(), Some("app0"));
        assert!(fired.redraw);
        assert_eq!(
            tick_commands(&fired),
            vec![LauncherCommand::TogglePin("app0".into())]
        );
        assert!(fired.deadline.is_none());
        let release = runtime.release_enter();
        assert!(release.commands.is_empty());
        let idle = runtime.state.tick(now + Duration::from_millis(KEYBOARD_HOLD_MS));
        assert!(!idle.redraw);
        assert!(idle.deadline.is_none());
        assert!(!runtime.animating(now + Duration::from_millis(KEYBOARD_HOLD_MS)));
    }

    #[test]
    fn command_row_arms_on_return_and_runs_on_release_or_click() {
        let now = base();
        let mut runtime = LauncherRuntime::new();
        runtime.open_fresh(now);
        runtime.press_key(LauncherKey::Text("echo hi".into()), false, now);
        assert!(runtime.state.results.is_empty());
        assert!(runtime.state.command_row_visible());
        let press = runtime.press_key(LauncherKey::Enter, false, now);
        assert!(press.handled);
        assert!(runtime.state.hold.is_some());
        let release = runtime.release_enter();
        assert_eq!(
            release.commands,
            vec![
                LauncherCommand::ForceClose,
                LauncherCommand::Run("echo hi".into()),
            ]
        );
        let click = runtime.press_hit(LauncherHit::Command, now);
        assert_eq!(
            click.commands,
            vec![
                LauncherCommand::ForceClose,
                LauncherCommand::Run("echo hi".into()),
            ]
        );
    }

    #[test]
    fn repeat_ignores_activation_and_escape_but_repeats_navigation() {
        let now = base();
        let mut runtime = runtime_with_results(3, now);
        let enter = runtime.press_key(LauncherKey::Enter, false, now);
        assert!(enter.handled);
        let repeat = runtime.repeat_key(LauncherKey::Enter, false, now);
        assert!(repeat.handled);
        assert!(repeat.commands.is_empty());
        assert!(runtime.state.hold.is_some());
        let escape = runtime.repeat_key(LauncherKey::Escape, false, now);
        assert!(escape.handled);
        assert!(escape.commands.is_empty());
        let down = runtime.repeat_key(LauncherKey::Down, false, now);
        assert!(down.handled && down.redraw);
        assert_eq!(runtime.state.selected, 1);
    }

    #[test]
    fn escape_requests_close_and_cancels_hold() {
        let now = base();
        let mut runtime = runtime_with_results(2, now);
        runtime.press_key(LauncherKey::Enter, false, now);
        let escape = runtime.press_key(LauncherKey::Escape, false, now);
        assert_eq!(escape.commands, vec![LauncherCommand::Close]);
        assert!(escape.redraw);
        assert!(runtime.state.hold.is_none());
    }

    #[test]
    fn text_input_shortcuts_and_debounce_tick() {
        let now = base();
        let mut runtime = LauncherRuntime::new();
        runtime.open_fresh(now);
        let insert = runtime.press_key(LauncherKey::Text("abc".into()), false, now);
        assert!(insert.redraw);
        let early = runtime.state.tick(now);
        assert_eq!(
            early.deadline,
            Some(now + Duration::from_millis(SEARCH_DEBOUNCE_MS))
        );
        assert!(early.search.is_none());
        let fired = runtime
            .state
            .tick(now + Duration::from_millis(SEARCH_DEBOUNCE_MS));
        assert_eq!(fired.search.as_deref(), Some("abc"));
        assert_eq!(
            tick_commands(&fired),
            vec![LauncherCommand::Search("abc".into())]
        );
        let idle = runtime
            .state
            .tick(now + Duration::from_millis(SEARCH_DEBOUNCE_MS));
        assert!(!idle.redraw);
        assert!(idle.deadline.is_none());
        let select_all = runtime.press_key(LauncherKey::SelectAll, false, now);
        assert!(select_all.handled && select_all.redraw);
        let copy = runtime.press_key(LauncherKey::Copy, false, now);
        assert_eq!(copy.clipboard_copy.as_deref(), Some("abc"));
        let cut = runtime.press_key(LauncherKey::Cut, false, now);
        assert_eq!(cut.clipboard_copy.as_deref(), Some("abc"));
        assert!(cut.redraw);
        assert!(runtime.state.query().is_empty());
        let paste = runtime.press_key(LauncherKey::Paste, false, now);
        assert!(paste.clipboard_paste);
        assert!(!paste.redraw);
    }

    #[test]
    fn clipboard_results_require_matching_generation_and_open_input() {
        assert!(accept_clipboard_result(3, 3, true));
        assert!(!accept_clipboard_result(2, 3, true));
        assert!(!accept_clipboard_result(3, 3, false));
        let now = base();
        let mut runtime = LauncherRuntime::new();
        runtime.open_fresh(now);
        assert!(runtime.state.paste_text("pasted", now));
        assert_eq!(runtime.state.query(), "pasted");
        let fired = runtime
            .state
            .tick(now + Duration::from_millis(SEARCH_DEBOUNCE_MS));
        assert_eq!(fired.search.as_deref(), Some("pasted"));
    }

    #[test]
    fn pointer_hits_close_launch_hold_and_cancel_on_mismatch() {
        let now = base();
        let mut runtime = runtime_with_results(2, now);
        let outside = runtime.press_hit(LauncherHit::OutsideCard, now);
        assert_eq!(outside.commands, vec![LauncherCommand::Close]);
        let press = runtime.press_hit(LauncherHit::Row(1), now);
        assert!(press.redraw);
        assert!(runtime.state.hold.is_some());
        let release = runtime.release_hit(LauncherHit::Row(1));
        assert_eq!(
            release.commands,
            vec![
                LauncherCommand::ForceClose,
                LauncherCommand::Launch("app1".into()),
            ]
        );
        assert!(release.redraw);
        runtime.press_hit(LauncherHit::Row(0), now);
        let fired = runtime
            .state
            .tick(now + Duration::from_millis(MOUSE_HOLD_MS));
        assert_eq!(
            tick_commands(&fired),
            vec![LauncherCommand::TogglePin("app0".into())]
        );
        let after = runtime.release_hit(LauncherHit::Row(0));
        assert!(after.commands.is_empty());
        assert!(after.redraw);
        runtime.press_hit(LauncherHit::Row(0), now);
        let mismatch = runtime.release_hit(LauncherHit::Row(1));
        assert!(mismatch.commands.is_empty());
        assert!(runtime.state.hold.is_none());
    }

    #[test]
    fn pointer_hover_wheel_and_cursor_targets() {
        let now = base();
        assert!(hit_uses_pointer(LauncherHit::Row(0)));
        assert!(hit_uses_pointer(LauncherHit::Command));
        assert!(!hit_uses_pointer(LauncherHit::OutsideCard));
        assert!(!hit_uses_pointer(LauncherHit::InsideCard));
        assert!(!hit_uses_pointer(LauncherHit::Search));
        let mut runtime = runtime_with_results(40, now);
        assert!(runtime.wheel_scroll(60.0, now));
        assert_eq!(runtime.state.scroll, 60.0);
        assert!(runtime.hover_hit(LauncherHit::Row(2)));
        assert_eq!(runtime.state.hover, Some(2));
        assert!(runtime.hover_hit(LauncherHit::InsideCard));
        assert_eq!(runtime.state.hover, None);
        let max = runtime.state.max_scroll();
        assert!(max > 0.0);
        assert!(runtime.wheel_scroll(-100000.0, now));
        assert_eq!(runtime.state.scroll, 0.0);
        assert!(runtime.wheel_scroll(100000.0, now));
        assert_eq!(runtime.state.scroll, max);
        assert!(!runtime.wheel_scroll(10.0, now));
    }

    #[test]
    fn tick_deadline_tracks_debounce_hold_and_animation() {
        let now = base();
        let mut runtime = runtime_with_results(3, now);
        let down = runtime.press_key(LauncherKey::Down, false, now);
        assert!(down.redraw);
        let tick = runtime.state.tick(now + Duration::from_millis(50));
        assert_eq!(tick.deadline, Some(now + Duration::from_millis(120)));
        assert!(tick.redraw);
        let press =
            runtime.press_key(LauncherKey::Enter, false, now + Duration::from_millis(50));
        assert!(press.handled);
        let tick = runtime.state.tick(now + Duration::from_millis(60));
        assert_eq!(tick.deadline, Some(now + Duration::from_millis(120)));
        let tick = runtime.state.tick(now + Duration::from_millis(900));
        assert_eq!(
            tick.deadline,
            Some(now + Duration::from_millis(50 + KEYBOARD_HOLD_MS))
        );
        let mut typing = LauncherRuntime::new();
        typing.open_fresh(now);
        typing.press_key(LauncherKey::Text("q".into()), false, now);
        let tick = typing.state.tick(now);
        assert_eq!(
            tick.deadline,
            Some(now + Duration::from_millis(SEARCH_DEBOUNCE_MS))
        );
    }

    #[test]
    fn runtime_idle_after_open_and_close_animation() {
        let now = base();
        let mut runtime = runtime_with_results(2, now);
        assert!(!runtime.animating(now + Duration::from_millis(600)));
        assert!(!runtime
            .state
            .tick(now + Duration::from_millis(600))
            .redraw);
        let mut closing = LauncherRuntime::new();
        closing.open_fresh(now);
        closing.surface_ready(now);
        assert!(closing.animating(now));
        closing.request_close(now + Duration::from_millis(100));
        assert!(closing.animating(now + Duration::from_millis(200)));
        assert!(closing.close_anim_finished(now + Duration::from_millis(600)));
        assert!(!closing.animating(now + Duration::from_millis(600)));
        let press = closing.press_hit(LauncherHit::OutsideCard, now + Duration::from_millis(200));
        assert!(press.commands.is_empty());
    }
}
