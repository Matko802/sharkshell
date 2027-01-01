use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use super::auth::SecretBytes;

pub const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
pub const CONTENT_HEIGHT_DURATION: Duration = Duration::from_millis(400);
pub const CONTENT_OPACITY_DURATION: Duration = Duration::from_millis(250);
pub const DIM_DURATION: Duration = Duration::from_millis(350);
pub const MENU_ANIM_DURATION: Duration = Duration::from_millis(500);
const CURVE_DEFAULT_SPATIAL: [f32; 6] = [0.38, 1.21, 0.22, 1.0, 1.0, 1.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockPhase {
    Unlocked,
    Requesting,
    Locked,
    Unlocking,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockAction {
    UnlockAndDestroy,
    DestroyLock,
}

#[derive(Clone, Debug)]
pub struct SessionState {
    phase: LockPhase,
    desired_locked: bool,
    needs_retry: bool,
    generation: u64,
    outputs: BTreeSet<u32>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            phase: LockPhase::Unlocked,
            desired_locked: false,
            needs_retry: false,
            generation: 0,
            outputs: BTreeSet::new(),
        }
    }
}

impl SessionState {
    pub fn phase(&self) -> LockPhase {
        self.phase
    }

    pub fn desired_locked(&self) -> bool {
        self.desired_locked
    }

    pub fn accepts_surfaces(&self) -> bool {
        matches!(self.phase, LockPhase::Requesting | LockPhase::Locked)
    }

    #[cfg(test)]
    pub fn needs_retry(&self) -> bool {
        self.needs_retry
    }

    #[cfg(test)]
    pub fn outputs(&self) -> impl Iterator<Item = u32> + '_ {
        self.outputs.iter().copied()
    }

    pub fn add_output(&mut self, id: u32) -> bool {
        self.outputs.insert(id)
    }

    pub fn remove_output(&mut self, id: u32) -> bool {
        self.outputs.remove(&id)
    }

    pub fn request_lock(&mut self) -> Option<u64> {
        self.desired_locked = true;
        if self.phase != LockPhase::Unlocked {
            return None;
        }
        self.needs_retry = false;
        self.generation = self.generation.wrapping_add(1).max(1);
        self.phase = LockPhase::Requesting;
        Some(self.generation)
    }

    pub fn on_locked(&mut self, generation: u64) -> Option<Vec<u32>> {
        if generation != self.generation || self.phase != LockPhase::Requesting {
            return None;
        }
        self.phase = LockPhase::Locked;
        self.needs_retry = false;
        Some(self.outputs.iter().copied().collect())
    }

    pub fn on_finished(&mut self, generation: u64) -> bool {
        if generation != self.generation
            || !matches!(self.phase, LockPhase::Requesting | LockPhase::Locked)
        {
            return false;
        }
        self.phase = LockPhase::Unlocked;
        self.needs_retry = self.desired_locked;
        self.needs_retry
    }

    pub fn take_retry(&mut self) -> Option<u64> {
        if !self.needs_retry || !self.desired_locked || self.phase != LockPhase::Unlocked {
            return None;
        }
        self.needs_retry = false;
        self.generation = self.generation.wrapping_add(1).max(1);
        self.phase = LockPhase::Requesting;
        Some(self.generation)
    }

    pub fn request_unlock(&mut self) -> Option<(u64, LockAction)> {
        self.desired_locked = false;
        self.needs_retry = false;
        match self.phase {
            LockPhase::Requesting => {
                self.phase = LockPhase::Unlocking;
                Some((self.generation, LockAction::DestroyLock))
            }
            LockPhase::Locked => {
                self.phase = LockPhase::Unlocking;
                Some((self.generation, LockAction::UnlockAndDestroy))
            }
            LockPhase::Unlocked | LockPhase::Unlocking => None,
        }
    }

    pub fn complete_unlock(&mut self) {
        if self.phase == LockPhase::Unlocking {
            self.phase = LockPhase::Unlocked;
        }
    }

    pub fn abort_request(&mut self) {
        self.desired_locked = false;
        self.needs_retry = false;
        if self.phase == LockPhase::Requesting {
            self.phase = LockPhase::Unlocked;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Easing {
    Linear,
    OutCubic,
    DefaultSpatial,
}

fn bezier_eval(values: &[f32; 6], progress: f32) -> f32 {
    let u = progress.clamp(0.0, 1.0);
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return values[5];
    }
    let x1 = values[0];
    let y1 = values[1];
    let x2 = values[2];
    let y2 = values[3];
    let x3 = values[4];
    let y3 = values[5];
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..24 {
        let t = (lo + hi) * 0.5;
        let mt = 1.0 - t;
        let x = 3.0 * mt * mt * t * x1 + 3.0 * mt * t * t * x2 + t * t * t * x3;
        if x < u {
            lo = t;
        } else {
            hi = t;
        }
    }
    let t = (lo + hi) * 0.5;
    let mt = 1.0 - t;
    3.0 * mt * mt * t * y1 + 3.0 * mt * t * t * y2 + t * t * t * y3
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Anim {
    from: f32,
    to: f32,
    started: Option<Instant>,
    duration: Duration,
    easing: Easing,
}

impl Anim {
    fn new(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            started: None,
            duration: Duration::ZERO,
            easing: Easing::Linear,
        }
    }

    fn target(&self) -> f32 {
        self.to
    }

    fn value(&self, now: Instant) -> f32 {
        let Some(start) = self.started else {
            return self.to;
        };
        if self.duration.is_zero() {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(start).as_secs_f32();
        let total = self.duration.as_secs_f32();
        if total <= 0.0 || elapsed >= total {
            return self.to;
        }
        let t = (elapsed / total).clamp(0.0, 1.0);
        let eased = match self.easing {
            Easing::Linear => t,
            Easing::OutCubic => 1.0 - (1.0 - t).powi(3),
            Easing::DefaultSpatial => bezier_eval(&CURVE_DEFAULT_SPATIAL, t),
        };
        self.from + (self.to - self.from) * eased
    }

    fn retarget(
        &mut self,
        target: f32,
        now: Instant,
        duration: Duration,
        easing: Easing,
    ) {
        if (self.to - target).abs() <= f32::EPSILON {
            return;
        }
        let current = self.value(now);
        if (current - target).abs() <= f32::EPSILON {
            self.from = target;
            self.to = target;
            self.started = None;
            return;
        }
        self.from = current;
        self.to = target;
        self.started = Some(now);
        self.duration = duration;
        self.easing = easing;
    }

    fn snap(&mut self, value: f32) {
        self.from = value;
        self.to = value;
        self.started = None;
        self.duration = Duration::ZERO;
    }

    fn animating(&self, now: Instant) -> bool {
        let Some(start) = self.started else {
            return false;
        };
        if (self.to - self.from).abs() <= f32::EPSILON {
            return false;
        }
        now < start + self.duration
    }

    fn deadline(&self, now: Instant) -> Option<Instant> {
        if self.animating(now) {
            self.started.map(|start| start + self.duration)
        } else {
            None
        }
    }
}

pub struct UiSession {
    password: Vec<u8>,
    failure: bool,
    auth_in_progress: bool,
    content_shown: bool,
    height_anim: Anim,
    opacity_anim: Anim,
    dim_anim: Anim,
    idle_deadline: Option<Instant>,
    force_close_power_pending: bool,
    menu_open: bool,
    menu_offset: Anim,
}

impl Default for UiSession {
    fn default() -> Self {
        Self {
            password: Vec::new(),
            failure: false,
            auth_in_progress: false,
            content_shown: true,
            height_anim: Anim::new(1.0),
            opacity_anim: Anim::new(1.0),
            dim_anim: Anim::new(0.0),
            idle_deadline: None,
            force_close_power_pending: false,
            menu_open: false,
            menu_offset: Anim::new(1.0),
        }
    }
}

impl Drop for UiSession {
    fn drop(&mut self) {
        self.clear_password();
    }
}

impl UiSession {
    fn clear_password(&mut self) {
        for byte in self.password.iter_mut() {
            unsafe {
                std::ptr::write_volatile(byte, 0);
            }
        }
        self.password.clear();
    }

    pub fn content_shown(&self) -> bool {
        self.content_shown
    }

    pub fn failure(&self) -> bool {
        self.failure
    }

    pub fn auth_in_progress(&self) -> bool {
        self.auth_in_progress
    }

    #[cfg(test)]
    pub fn password_len(&self) -> usize {
        self.password.len()
    }

    pub fn password_chars(&self) -> usize {
        std::str::from_utf8(&self.password)
            .map(|text| text.chars().count())
            .unwrap_or(self.password.len())
    }

    #[cfg(test)]
    pub fn password_is_empty(&self) -> bool {
        self.password.is_empty()
    }

    pub fn height_progress(&self, now: Instant) -> f32 {
        self.height_anim.value(now).clamp(0.0, 1.0)
    }

    pub fn opacity_progress(&self, now: Instant) -> f32 {
        self.opacity_anim.value(now).clamp(0.0, 1.0)
    }

    pub fn dim_opacity(&self, now: Instant) -> f32 {
        self.dim_anim.value(now).clamp(0.0, 1.0)
    }

    pub fn menu_open(&self) -> bool {
        self.menu_open
    }

    pub fn menu_offset(&self, now: Instant) -> f32 {
        self.menu_offset.value(now)
    }

    pub fn menu_visible(&self, now: Instant) -> bool {
        self.menu_open || self.menu_offset(now) < 1.0
    }

    pub fn set_menu_open(&mut self, open: bool, now: Instant) {
        if self.menu_open == open {
            return;
        }
        self.menu_open = open;
        let target = if open { 0.0 } else { 1.0 };
        self.menu_offset.retarget(
            target,
            now,
            MENU_ANIM_DURATION,
            Easing::DefaultSpatial,
        );
    }

    pub fn close_menu_immediate(&mut self) {
        self.menu_open = false;
        self.menu_offset.snap(1.0);
    }

    pub fn chrome_animating(&self, now: Instant) -> bool {
        self.height_anim.animating(now)
            || self.opacity_anim.animating(now)
            || self.dim_anim.animating(now)
    }

    pub fn menu_animating(&self, now: Instant) -> bool {
        self.menu_offset.animating(now)
    }

    #[cfg(test)]
    pub fn animating(&self, now: Instant) -> bool {
        self.chrome_animating(now) || self.menu_animating(now)
    }

    pub fn next_deadline(&self, now: Instant) -> Option<Instant> {
        let mut deadline: Option<Instant> = None;
        let mut consider = |value: Option<Instant>| {
            if let Some(value) = value {
                deadline = Some(deadline.map_or(value, |current| current.min(value)));
            }
        };
        if self.content_shown {
            consider(self.idle_deadline);
        }
        consider(self.height_anim.deadline(now));
        consider(self.opacity_anim.deadline(now));
        consider(self.dim_anim.deadline(now));
        consider(self.menu_offset.deadline(now));
        deadline
    }

    pub fn reset_for_lock(&mut self, now: Instant) {
        self.clear_password();
        self.failure = false;
        self.auth_in_progress = false;
        self.content_shown = true;
        self.height_anim.snap(1.0);
        self.opacity_anim.snap(1.0);
        self.idle_deadline = Some(now + IDLE_TIMEOUT);
        self.force_close_power_pending = true;
        self.menu_open = false;
        self.menu_offset.snap(1.0);
    }

    pub fn reset_for_unlock(&mut self) {
        self.clear_password();
        self.failure = false;
        self.auth_in_progress = false;
        self.idle_deadline = None;
        self.force_close_power_pending = true;
        self.menu_open = false;
        self.menu_offset.snap(1.0);
    }

    pub fn take_force_close_power(&mut self) -> bool {
        let pending = self.force_close_power_pending;
        self.force_close_power_pending = false;
        pending
    }

    pub fn wake(&mut self, now: Instant) -> bool {
        let changed = !self.content_shown
            || self.height_anim.target() != 1.0
            || self.opacity_anim.target() != 1.0;
        self.content_shown = true;
        self.height_anim.retarget(
            1.0,
            now,
            CONTENT_HEIGHT_DURATION,
            Easing::OutCubic,
        );
        self.opacity_anim.retarget(
            1.0,
            now,
            CONTENT_OPACITY_DURATION,
            Easing::OutCubic,
        );
        self.idle_deadline = Some(now + IDLE_TIMEOUT);
        changed
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        let Some(deadline) = self.idle_deadline else {
            return false;
        };
        if !self.content_shown || now < deadline {
            return false;
        }
        self.content_shown = false;
        self.idle_deadline = None;
        self.height_anim.retarget(
            0.0,
            now,
            CONTENT_HEIGHT_DURATION,
            Easing::OutCubic,
        );
        self.opacity_anim.retarget(
            0.0,
            now,
            CONTENT_OPACITY_DURATION,
            Easing::OutCubic,
        );
        self.force_close_power_pending = true;
        if self.menu_open {
            self.menu_open = false;
            self.menu_offset.snap(1.0);
        }
        true
    }

    pub fn insert_char(&mut self, ch: char, now: Instant) -> bool {
        if self.auth_in_progress || ch.is_control() {
            return false;
        }
        let mut buf = [0u8; 4];
        let encoded = ch.encode_utf8(&mut buf);
        self.password.extend_from_slice(encoded.as_bytes());
        self.failure = false;
        self.wake(now);
        true
    }

    pub fn backspace(&mut self, now: Instant) -> bool {
        if self.auth_in_progress || self.password.is_empty() {
            return false;
        }
        let text = std::str::from_utf8(&self.password).ok();
        let new_len = match text {
            Some(text) => {
                let mut chars = text.char_indices();
                match chars.next_back() {
                    Some((index, _)) => index,
                    None => return false,
                }
            }
            None => {
                self.password.pop();
                self.password.len()
            }
        };
        for byte in &mut self.password[new_len..] {
            unsafe {
                std::ptr::write_volatile(byte, 0);
            }
        }
        self.password.truncate(new_len);
        self.failure = false;
        self.wake(now);
        true
    }

    pub fn can_submit(&self) -> bool {
        !self.auth_in_progress && !self.password.is_empty()
    }

    pub fn begin_auth(&mut self, now: Instant) -> Option<SecretBytes> {
        if !self.can_submit() {
            return None;
        }
        let secret = SecretBytes::new(self.password.clone())?;
        self.auth_in_progress = true;
        self.wake(now);
        Some(secret)
    }

    pub fn cancel_auth(&mut self) {
        self.auth_in_progress = false;
    }

    pub fn on_auth_success(&mut self) {
        self.auth_in_progress = false;
        self.failure = false;
        self.clear_password();
        self.idle_deadline = None;
    }

    pub fn on_auth_failure(&mut self, now: Instant) {
        self.auth_in_progress = false;
        self.clear_password();
        self.failure = true;
        self.wake(now);
    }

    pub fn set_dim_target(&mut self, target: f32, now: Instant, animate: bool) -> bool {
        let target = target.clamp(0.0, 1.0);
        if (self.dim_anim.target() - target).abs() <= f32::EPSILON {
            return false;
        }
        if animate {
            self.dim_anim
                .retarget(target, now, DIM_DURATION, Easing::Linear);
        } else {
            self.dim_anim.snap(target);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_request_and_deny_transitions() {
        let mut state = SessionState::default();
        assert_eq!(state.phase(), LockPhase::Unlocked);
        let generation = state.request_lock().unwrap();
        assert_eq!(state.phase(), LockPhase::Requesting);
        assert_eq!(state.request_lock(), None);
        assert!(state.on_finished(generation));
        assert_eq!(state.phase(), LockPhase::Unlocked);
        assert!(state.desired_locked());
        assert!(state.needs_retry());
        let retry_generation = state.take_retry().unwrap();
        assert_ne!(retry_generation, generation);
        assert_eq!(state.phase(), LockPhase::Requesting);
        assert_eq!(state.on_locked(retry_generation), Some(Vec::new()));
        assert_eq!(state.phase(), LockPhase::Locked);
        assert!(state.desired_locked());
    }

    #[test]
    fn surfaces_are_accepted_before_and_after_locked() {
        let mut state = SessionState::default();
        assert!(!state.accepts_surfaces());
        let generation = state.request_lock().unwrap();
        assert!(state.accepts_surfaces());
        assert!(state.on_finished(generation));
        assert!(!state.accepts_surfaces());
        let retry_generation = state.take_retry().unwrap();
        assert!(state.accepts_surfaces());
        assert!(state.on_locked(retry_generation).is_some());
        assert!(state.accepts_surfaces());
        assert!(state.request_unlock().is_some());
        assert!(!state.accepts_surfaces());
        state.complete_unlock();
        assert!(!state.accepts_surfaces());
    }

    #[test]
    fn outputs_are_tracked_and_snapshotted_on_locked() {
        let mut state = SessionState::default();
        assert!(state.add_output(2));
        assert!(state.add_output(1));
        assert!(!state.add_output(1));
        let generation = state.request_lock().unwrap();
        assert_eq!(state.on_locked(generation), Some(vec![1, 2]));
        assert!(state.add_output(3));
        assert_eq!(state.outputs().collect::<Vec<_>>(), vec![1, 2, 3]);
        assert!(state.remove_output(2));
        assert!(!state.remove_output(2));
        assert_eq!(state.outputs().collect::<Vec<_>>(), vec![1, 3]);
    }

    #[test]
    fn unlock_is_idempotent_and_uses_unlock_request_when_locked() {
        let mut state = SessionState::default();
        assert_eq!(state.request_unlock(), None);
        let generation = state.request_lock().unwrap();
        assert!(state.on_locked(generation).is_some());
        assert_eq!(
            state.request_unlock(),
            Some((generation, LockAction::UnlockAndDestroy))
        );
        assert_eq!(state.request_unlock(), None);
        state.complete_unlock();
        assert_eq!(state.phase(), LockPhase::Unlocked);
        assert_eq!(state.request_unlock(), None);
    }

    #[test]
    fn requesting_unlock_uses_destroy_lock() {
        let mut state = SessionState::default();
        let generation = state.request_lock().unwrap();
        assert_eq!(
            state.request_unlock(),
            Some((generation, LockAction::DestroyLock))
        );
        state.complete_unlock();
        assert_eq!(state.phase(), LockPhase::Unlocked);
    }

    #[test]
    fn stale_finish_does_not_disturb_relock() {
        let mut state = SessionState::default();
        let first = state.request_lock().unwrap();
        assert!(state.on_locked(first).is_some());
        assert_eq!(state.request_unlock().unwrap().1, LockAction::UnlockAndDestroy);
        state.complete_unlock();
        let second = state.request_lock().unwrap();
        assert_eq!(state.phase(), LockPhase::Requesting);
        assert!(!state.on_finished(first));
        assert_eq!(state.phase(), LockPhase::Requesting);
        assert_eq!(state.generation, second);
        assert_eq!(state.on_locked(second), Some(Vec::new()));
    }

    #[test]
    fn finished_while_unwanted_does_not_retry() {
        let mut state = SessionState::default();
        let generation = state.request_lock().unwrap();
        assert_eq!(state.request_unlock().unwrap().1, LockAction::DestroyLock);
        state.complete_unlock();
        assert!(!state.on_finished(generation));
        assert!(!state.needs_retry());
        assert_eq!(state.take_retry(), None);
    }

    #[test]
    fn idle_timer_hides_then_wake_shows_with_easing() {
        let now = Instant::now();
        let mut ui = UiSession::default();
        ui.reset_for_lock(now);
        assert!(ui.content_shown());
        assert!(ui.take_force_close_power());
        assert!(!ui.take_force_close_power());
        assert_eq!(ui.next_deadline(now), Some(now + IDLE_TIMEOUT));
        assert!(!ui.tick(now + Duration::from_millis(9999)));
        assert!(ui.content_shown());
        let hide_at = now + IDLE_TIMEOUT;
        assert!(ui.tick(hide_at));
        assert!(!ui.content_shown());
        assert_eq!(ui.height_progress(hide_at), 1.0);
        assert_eq!(ui.opacity_progress(hide_at), 1.0);
        let height_mid = hide_at + Duration::from_millis(200);
        assert!((ui.height_progress(height_mid) - 0.125).abs() < 0.001);
        let opacity_mid = hide_at + Duration::from_millis(125);
        assert!((ui.opacity_progress(opacity_mid) - 0.125).abs() < 0.001);
        assert!(ui.animating(height_mid));
        let done = hide_at + CONTENT_HEIGHT_DURATION;
        assert_eq!(ui.height_progress(done), 0.0);
        assert_eq!(ui.opacity_progress(done), 0.0);
        assert!(!ui.animating(done));
        assert!(ui.take_force_close_power());
        let wake_at = done + Duration::from_secs(1);
        assert!(ui.wake(wake_at));
        assert!(ui.content_shown());
        assert_eq!(
            ui.next_deadline(wake_at),
            Some(wake_at + CONTENT_OPACITY_DURATION)
        );
        assert_eq!(ui.height_progress(wake_at), 0.0);
        let mid = wake_at + Duration::from_millis(200);
        assert!((ui.height_progress(mid) - 0.875).abs() < 0.001);
        let end = wake_at + CONTENT_HEIGHT_DURATION;
        assert_eq!(ui.height_progress(end), 1.0);
        assert_eq!(ui.opacity_progress(end), 1.0);
        assert!(!ui.animating(end));
        assert_eq!(ui.next_deadline(end), Some(wake_at + IDLE_TIMEOUT));
    }

    #[test]
    fn password_editing_failure_and_in_progress_state() {
        let now = Instant::now();
        let mut ui = UiSession::default();
        ui.reset_for_lock(now);
        assert!(!ui.can_submit());
        assert!(ui.begin_auth(now).is_none());
        assert_eq!(ui.password_len(), 0);
        assert!(ui.insert_char('a', now));
        assert!(ui.insert_char('é', now));
        assert!(ui.insert_char('😀', now));
        assert_eq!(ui.password_len(), 1 + 2 + 4);
        assert_eq!(ui.password_chars(), 3);
        assert!(!ui.insert_char('\n', now));
        assert!(!ui.insert_char('\u{7f}', now));
        assert!(ui.backspace(now));
        assert_eq!(ui.password_chars(), 2);
        assert_eq!(ui.password_len(), 3);
        let secret = ui.begin_auth(now).unwrap();
        assert_eq!(secret.as_bytes(), "aé".as_bytes());
        assert!(ui.auth_in_progress());
        assert!(!ui.can_submit());
        assert!(!ui.insert_char('b', now));
        assert!(!ui.backspace(now));
        assert!(ui.begin_auth(now).is_none());
        ui.on_auth_failure(now);
        assert!(!ui.auth_in_progress());
        assert!(ui.failure());
        assert!(ui.password_is_empty());
        assert!(!ui.can_submit());
        assert!(ui.insert_char('x', now));
        assert!(!ui.failure());
        assert!(ui.begin_auth(now).is_some());
        ui.on_auth_success();
        assert!(!ui.auth_in_progress());
        assert!(!ui.failure());
        assert!(ui.password_is_empty());
        assert!(ui.idle_deadline.is_none());
        ui.reset_for_unlock();
        assert!(ui.password_is_empty());
        assert!(!ui.failure());
        assert!(!ui.auth_in_progress());
        assert_eq!(ui.next_deadline(now), None);
    }

    #[test]
    fn editing_resets_idle_timer() {
        let now = Instant::now();
        let mut ui = UiSession::default();
        ui.reset_for_lock(now);
        let edit_at = now + Duration::from_secs(5);
        assert!(ui.insert_char('a', edit_at));
        assert_eq!(ui.next_deadline(edit_at), Some(edit_at + IDLE_TIMEOUT));
        let backspace_at = edit_at + Duration::from_secs(5);
        assert!(ui.backspace(backspace_at));
        assert_eq!(
            ui.next_deadline(backspace_at),
            Some(backspace_at + IDLE_TIMEOUT)
        );
        assert!(!ui.backspace(backspace_at));
        assert!(ui.tick(backspace_at + IDLE_TIMEOUT));
    }

    #[test]
    fn dim_overlay_animates_over_350ms() {
        let now = Instant::now();
        let mut ui = UiSession::default();
        assert!(ui.set_dim_target(0.7, now, false));
        assert_eq!(ui.dim_opacity(now), 0.7);
        assert!(!ui.animating(now));
        let fade_at = now + Duration::from_secs(2);
        assert!(ui.set_dim_target(0.0, fade_at, true));
        assert!(!ui.set_dim_target(0.0, fade_at, true));
        assert!(ui.animating(fade_at));
        let mid = fade_at + Duration::from_millis(175);
        assert!((ui.dim_opacity(mid) - 0.35).abs() < 0.001);
        let end = fade_at + DIM_DURATION;
        assert_eq!(ui.dim_opacity(end), 0.0);
        assert!(!ui.animating(end));
        assert!(!ui.set_dim_target(0.0, end, true));
        assert!(ui.set_dim_target(2.0, end, false));
        assert_eq!(ui.dim_opacity(end), 1.0);
    }

    #[test]
    fn reset_for_lock_stops_previous_auth_and_snaps_visible() {
        let now = Instant::now();
        let mut ui = UiSession::default();
        ui.reset_for_lock(now);
        ui.insert_char('a', now);
        ui.begin_auth(now).unwrap();
        ui.on_auth_failure(now);
        ui.tick(now + IDLE_TIMEOUT);
        ui.reset_for_lock(now + IDLE_TIMEOUT + Duration::from_millis(50));
        assert!(ui.content_shown());
        assert_eq!(
            ui.height_progress(now + IDLE_TIMEOUT + Duration::from_millis(50)),
            1.0
        );
        assert!(ui.password_is_empty());
        assert!(!ui.failure());
        assert!(!ui.auth_in_progress());
        assert!(ui.take_force_close_power());
    }

    #[test]
    fn menu_open_and_close_animation_follows_qs_card_timing() {
        let now = Instant::now();
        let mut ui = UiSession::default();
        assert!(!ui.menu_open());
        assert_eq!(ui.menu_offset(now), 1.0);
        assert!(!ui.menu_visible(now));
        ui.set_menu_open(true, now);
        assert!(ui.menu_open());
        assert!(ui.menu_visible(now));
        assert!((ui.menu_offset(now) - 1.0).abs() < 0.001);
        assert!(ui.animating(now));
        let mid = now + Duration::from_millis(250);
        assert!(ui.menu_offset(mid) < 1.0);
        let done = now + MENU_ANIM_DURATION;
        assert!((ui.menu_offset(done) - 0.0).abs() < 0.001);
        assert!(!ui.animating(done));
        ui.set_menu_open(false, done);
        assert!(!ui.menu_open());
        assert!(ui.menu_visible(done));
        let closed = done + MENU_ANIM_DURATION;
        assert!((ui.menu_offset(closed) - 1.0).abs() < 0.001);
        assert!(!ui.menu_visible(closed));
        ui.set_menu_open(true, closed);
        ui.close_menu_immediate();
        assert!(!ui.menu_open());
        assert_eq!(ui.menu_offset(closed), 1.0);
    }

    #[test]
    fn idle_hide_closes_open_menu() {
        let now = Instant::now();
        let mut ui = UiSession::default();
        ui.reset_for_lock(now);
        ui.set_menu_open(true, now);
        ui.tick(now + IDLE_TIMEOUT);
        assert!(!ui.content_shown());
        assert!(!ui.menu_open());
        assert_eq!(ui.menu_offset(now + IDLE_TIMEOUT), 1.0);
    }
}
