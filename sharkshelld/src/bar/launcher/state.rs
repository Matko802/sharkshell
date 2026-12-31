use std::time::{Duration, Instant};

use crate::bar::model::LauncherResult;

pub const SEARCH_DEBOUNCE_MS: u64 = 130;
pub const KEYBOARD_HOLD_MS: u64 = 1000;
pub const MOUSE_HOLD_MS: u64 = 800;
pub const HOLD_PROGRESS_DELAY_MS: u64 = 150;
pub const LIST_HEIGHT_ANIM_MS: u64 = 70;
pub const HIGHLIGHT_ANIM_MS: u64 = 120;
pub const ROW_HEIGHT: f32 = 28.0;
pub const MAX_VISIBLE_ROWS: usize = 15;
pub const PAGE_STEP: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextEditor {
    pub text: String,
    pub cursor: usize,
    pub anchor: Option<usize>,
}

impl TextEditor {
    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.anchor = None;
    }

    fn clamp_boundary(&self, index: usize) -> usize {
        let mut index = index.min(self.text.len());
        while index > 0 && !self.text.is_char_boundary(index) {
            index -= 1;
        }
        index
    }

    pub fn cursor(&self) -> usize {
        self.clamp_boundary(self.cursor)
    }

    pub fn anchor(&self) -> Option<usize> {
        self.anchor.map(|value| self.clamp_boundary(value))
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor()?;
        let cursor = self.cursor();
        if anchor == cursor {
            return None;
        }
        if anchor < cursor {
            Some((anchor, cursor))
        } else {
            Some((cursor, anchor))
        }
    }

    pub fn selected_text(&self) -> Option<&str> {
        let (start, end) = self.selection()?;
        self.text.get(start..end)
    }

    pub fn has_selection(&self) -> bool {
        self.selection().is_some()
    }

    pub fn set_cursor(&mut self, index: usize, extend_selection: bool) {
        let index = self.clamp_boundary(index);
        if extend_selection {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor());
            }
            self.cursor = index;
            if self.anchor == Some(self.cursor) {
                self.anchor = None;
            }
        } else {
            self.cursor = index;
            self.anchor = None;
        }
    }

    pub fn select_all(&mut self) {
        if self.text.is_empty() {
            self.cursor = 0;
            self.anchor = None;
        } else {
            self.anchor = Some(0);
            self.cursor = self.text.len();
        }
    }

    fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            return false;
        };
        self.text.replace_range(start..end, "");
        self.cursor = start;
        self.anchor = None;
        true
    }

    pub fn insert_text(&mut self, input: &str) -> bool {
        let filtered: String = input.chars().filter(|ch| !ch.is_control()).collect();
        if filtered.is_empty() {
            return false;
        }
        self.delete_selection();
        let cursor = self.clamp_boundary(self.cursor);
        self.text.insert_str(cursor, &filtered);
        self.cursor = cursor + filtered.len();
        self.anchor = None;
        true
    }

    pub fn backspace(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let cursor = self.cursor();
        if cursor == 0 {
            return false;
        }
        let prev = self.text[..cursor]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
            .unwrap_or(0);
        self.text.replace_range(prev..cursor, "");
        self.cursor = prev;
        self.anchor = None;
        true
    }

    pub fn delete(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let cursor = self.cursor();
        if cursor >= self.text.len() {
            return false;
        }
        let next = self.text[cursor..]
            .char_indices()
            .nth(1)
            .map(|(index, _)| index + cursor)
            .unwrap_or(self.text.len());
        self.text.replace_range(cursor..next, "");
        self.anchor = None;
        true
    }

    pub fn move_left(&mut self, extend: bool) -> bool {
        if !extend {
            if let Some((start, _)) = self.selection() {
                self.cursor = start;
                self.anchor = None;
                return true;
            }
        }
        let cursor = self.cursor();
        if cursor == 0 {
            return false;
        }
        let prev = self.text[..cursor]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
            .unwrap_or(0);
        self.set_cursor(prev, extend);
        true
    }

    pub fn move_right(&mut self, extend: bool) -> bool {
        if !extend {
            if let Some((_, end)) = self.selection() {
                self.cursor = end;
                self.anchor = None;
                return true;
            }
        }
        let cursor = self.cursor();
        if cursor >= self.text.len() {
            return false;
        }
        let next = self.text[cursor..]
            .char_indices()
            .nth(1)
            .map(|(index, _)| index + cursor)
            .unwrap_or(self.text.len());
        self.set_cursor(next, extend);
        true
    }

    pub fn move_home(&mut self, extend: bool) -> bool {
        let before = (self.cursor, self.anchor);
        self.set_cursor(0, extend);
        before != (self.cursor, self.anchor)
    }

    pub fn move_end(&mut self, extend: bool) -> bool {
        let before = (self.cursor, self.anchor);
        self.set_cursor(self.text.len(), extend);
        before != (self.cursor, self.anchor)
    }

    pub fn cut(&mut self) -> Option<String> {
        let copied = self.selected_text()?.to_string();
        self.delete_selection();
        Some(copied)
    }

    pub fn copy(&self) -> Option<String> {
        self.selected_text().map(str::to_string)
    }

    pub fn index_for_x(&self, x: f32, advance: impl Fn(char) -> f32) -> usize {
        if x <= 0.0 {
            return 0;
        }
        let mut width = 0.0;
        for (index, ch) in self.text.char_indices() {
            let char_width = advance(ch).max(0.0);
            if x < width + char_width * 0.5 {
                return index;
            }
            let next = index + ch.len_utf8();
            if x < width + char_width {
                return next;
            }
            width += char_width;
        }
        self.text.len()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldSource {
    Kbd,
    Mouse,
    KbdCmd,
}

#[derive(Clone, Copy, Debug)]
pub struct HoldState {
    pub index: Option<usize>,
    pub source: HoldSource,
    pub started_at: Instant,
    pub duration: Duration,
    pub fired: bool,
    pub progress: f32,
}

impl HoldState {
    pub fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.started_at)
    }

    pub fn progress_at(&self, now: Instant) -> f32 {
        if self.source == HoldSource::KbdCmd {
            return 0.0;
        }
        if self.fired {
            return 1.0;
        }
        if self.duration.is_zero() {
            return 0.0;
        }
        (self.elapsed(now).as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatAnim {
    pub from: f32,
    pub to: f32,
    pub started_at: Instant,
    pub duration: Duration,
}

impl FloatAnim {
    fn progress(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return 1.0;
        }
        let t = (now.saturating_duration_since(self.started_at).as_secs_f32()
            / self.duration.as_secs_f32())
        .clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    pub fn value(&self, now: Instant) -> f32 {
        if now >= self.started_at + self.duration {
            self.to
        } else {
            self.from + (self.to - self.from) * self.progress(now)
        }
    }

    pub fn active(&self, now: Instant) -> bool {
        now < self.started_at + self.duration
    }

    pub fn end(&self) -> Instant {
        self.started_at + self.duration
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LauncherAction {
    Launch { index: usize, id: String },
    RunCommand(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TickOutcome {
    pub search: Option<String>,
    pub toggle_pin: Option<String>,
    pub redraw: bool,
    pub deadline: Option<Instant>,
}

pub struct LauncherState {
    pub editor: TextEditor,
    pub filter_query: String,
    pub debounce_deadline: Option<Instant>,
    pub selected: usize,
    pub hover: Option<usize>,
    pub mouse_over_list: bool,
    pub scroll: f32,
    pub list_height: f32,
    pub list_height_anim: Option<FloatAnim>,
    pub highlight_target: f32,
    pub highlight_anim: Option<FloatAnim>,
    pub hold: Option<HoldState>,
    pub pending_hold_id: Option<String>,
    pub closing: bool,
    pub pending_open: bool,
    pub results: Vec<LauncherResult>,
    pub pinned_ids: Vec<String>,
}

impl Default for LauncherState {
    fn default() -> Self {
        Self::new()
    }
}

impl LauncherState {
    pub fn new() -> Self {
        LauncherState {
            editor: TextEditor::default(),
            filter_query: String::new(),
            debounce_deadline: None,
            selected: 0,
            hover: None,
            mouse_over_list: false,
            scroll: 0.0,
            list_height: 0.0,
            list_height_anim: None,
            highlight_target: 0.0,
            highlight_anim: None,
            hold: None,
            pending_hold_id: None,
            closing: false,
            pending_open: false,
            results: Vec::new(),
            pinned_ids: Vec::new(),
        }
    }

    pub fn query(&self) -> &str {
        &self.editor.text
    }

    pub fn target_list_height(&self) -> f32 {
        if self.results.is_empty() {
            0.0
        } else {
            (self.results.len() as f32 * ROW_HEIGHT).min(MAX_VISIBLE_ROWS as f32 * ROW_HEIGHT)
        }
    }

    pub fn list_viewport_height(&self, now: Instant) -> f32 {
        self.current_list_height(now)
    }

    pub fn current_list_height(&self, now: Instant) -> f32 {
        self.list_height_anim
            .map(|anim| anim.value(now).max(0.0))
            .unwrap_or(self.list_height)
    }

    pub fn highlight_y(&self, now: Instant) -> f32 {
        self.highlight_anim
            .map(|anim| anim.value(now))
            .unwrap_or(self.highlight_target)
    }

    pub fn max_scroll(&self) -> f32 {
        (self.results.len() as f32 * ROW_HEIGHT - MAX_VISIBLE_ROWS as f32 * ROW_HEIGHT).max(0.0)
    }

    pub fn clamp_scroll(&mut self) -> bool {
        let clamped = self.scroll.clamp(0.0, self.max_scroll());
        if (clamped - self.scroll).abs() > 0.001 {
            self.scroll = clamped;
            true
        } else {
            self.scroll = clamped;
            false
        }
    }

    pub fn follow_selection(&mut self) -> bool {
        if self.results.is_empty() {
            return false;
        }
        let selected = self.selected.min(self.results.len() - 1);
        let viewport = self.target_list_height();
        let top = selected as f32 * ROW_HEIGHT;
        let bottom = top + ROW_HEIGHT;
        let old = self.scroll;
        if top < self.scroll {
            self.scroll = top;
        } else if bottom > self.scroll + viewport {
            self.scroll = bottom - viewport;
        }
        self.clamp_scroll();
        (self.scroll - old).abs() > 0.001
    }

    fn update_list_height(&mut self, now: Instant) {
        let target = self.target_list_height();
        let current = self.current_list_height(now);
        if (target - current).abs() > 0.01 {
            self.list_height_anim = Some(FloatAnim {
                from: current,
                to: target,
                started_at: now,
                duration: Duration::from_millis(LIST_HEIGHT_ANIM_MS),
            });
        } else {
            self.list_height_anim = None;
        }
        self.list_height = target;
    }

    fn animate_highlight_to(&mut self, target: f32, now: Instant) {
        let current = self.highlight_y(now);
        if (target - current).abs() > 0.01 {
            self.highlight_anim = Some(FloatAnim {
                from: current,
                to: target,
                started_at: now,
                duration: Duration::from_millis(HIGHLIGHT_ANIM_MS),
            });
        } else {
            self.highlight_anim = None;
        }
        self.highlight_target = target;
    }

    pub fn open_fresh(&mut self, _now: Instant) {
        self.editor.clear();
        self.filter_query.clear();
        self.debounce_deadline = None;
        self.selected = 0;
        self.hover = None;
        self.mouse_over_list = false;
        self.scroll = 0.0;
        self.list_height = self.target_list_height();
        self.list_height_anim = None;
        self.highlight_target = 0.0;
        self.highlight_anim = None;
        self.hold = None;
        self.pending_hold_id = None;
        self.closing = false;
        self.pending_open = true;
    }

    pub fn begin_close(&mut self) {
        self.cancel_hold();
        self.debounce_deadline = None;
        self.closing = true;
        self.pending_open = false;
        self.hover = None;
        self.mouse_over_list = false;
    }

    pub fn cancel_hold(&mut self) {
        self.hold = None;
    }

    pub fn cancel_mouse_hold(&mut self) {
        if self
            .hold
            .as_ref()
            .is_some_and(|hold| hold.source == HoldSource::Mouse)
        {
            self.hold = None;
        }
    }

    fn query_edited(&mut self, now: Instant) {
        self.cancel_hold();
        self.selected = 0;
        self.hover = None;
        self.mouse_over_list = false;
        self.debounce_deadline = Some(now + Duration::from_millis(SEARCH_DEBOUNCE_MS));
        self.animate_highlight_to(0.0, now);
        self.clamp_scroll();
        self.follow_selection();
    }

    pub fn set_query(&mut self, query: impl Into<String>, now: Instant) {
        let query = query.into();
        if self.editor.text == query {
            return;
        }
        self.editor.clear();
        self.editor.insert_text(&query);
        self.query_edited(now);
    }

    pub fn insert_text(&mut self, input: &str, now: Instant) -> bool {
        if !self.editor.insert_text(input) {
            return false;
        }
        self.query_edited(now);
        true
    }

    pub fn backspace(&mut self, now: Instant) -> bool {
        if !self.editor.backspace() {
            return false;
        }
        self.query_edited(now);
        true
    }

    pub fn delete(&mut self, now: Instant) -> bool {
        if !self.editor.delete() {
            return false;
        }
        self.query_edited(now);
        true
    }

    pub fn paste_text(&mut self, input: &str, now: Instant) -> bool {
        self.insert_text(input, now)
    }

    pub fn cut_text(&mut self, now: Instant) -> Option<String> {
        let copied = self.editor.cut()?;
        self.query_edited(now);
        Some(copied)
    }

    pub fn copy_text(&self) -> Option<String> {
        self.editor.copy()
    }

    pub fn select_all(&mut self) {
        self.editor.select_all();
    }

    pub fn move_cursor_left(&mut self, extend: bool) -> bool {
        self.editor.move_left(extend)
    }

    pub fn move_cursor_right(&mut self, extend: bool) -> bool {
        self.editor.move_right(extend)
    }

    pub fn move_cursor_home(&mut self, extend: bool) -> bool {
        self.editor.move_home(extend)
    }

    pub fn move_cursor_end(&mut self, extend: bool) -> bool {
        self.editor.move_end(extend)
    }

    pub fn set_cursor_from_x(&mut self, x: f32, advance: impl Fn(char) -> f32) -> bool {
        let index = self.editor.index_for_x(x, advance);
        let before = (self.editor.cursor, self.editor.anchor);
        self.editor.set_cursor(index, false);
        before != (self.editor.cursor, self.editor.anchor)
    }

    fn clamp_selection(&mut self, now: Instant) {
        let len = self.results.len();
        if len == 0 {
            if self.selected != 0 {
                self.selected = 0;
                self.animate_highlight_to(0.0, now);
            }
            self.hover = None;
            return;
        }
        if self.selected >= len {
            self.selected = len - 1;
            self.animate_highlight_to(self.selected as f32 * ROW_HEIGHT, now);
        }
        if self.hover.is_some_and(|index| index >= len) {
            self.hover = None;
        }
    }

    pub fn results_changed(
        &mut self,
        results: &[LauncherResult],
        pinned_ids: &[String],
        now: Instant,
    ) -> bool {
        let changed = self.results != results || self.pinned_ids != pinned_ids;
        self.results = results.to_vec();
        self.pinned_ids = pinned_ids.to_vec();
        if let Some(pending) = self.pending_hold_id.take() {
            if let Some(index) = self.results.iter().position(|result| Self::entry_id(result) == pending)
            {
                let next_y = index as f32 * ROW_HEIGHT;
                self.selected = index;
                self.animate_highlight_to(next_y, now);
                if let Some(hold) = self.hold.as_mut() {
                    hold.index = Some(index);
                }
            }
        }
        self.clamp_selection(now);
        if let Some(hold) = self.hold.as_ref() {
            if let Some(index) = hold.index {
                if index >= self.results.len() {
                    self.cancel_hold();
                }
            }
        }
        self.clamp_scroll();
        if !self.results.is_empty() {
            self.follow_selection();
        }
        if self.pending_hold_id.is_none() && self.selected >= self.results.len() {
            self.cancel_hold();
        }
        self.update_list_height(now);
        if self.highlight_anim.is_none() {
            self.highlight_target = self.selected as f32 * ROW_HEIGHT;
        }
        changed
    }

    pub fn move_selection(&mut self, delta: i32, now: Instant) -> bool {
        if self.results.is_empty() {
            return false;
        }
        let max = self.results.len().saturating_sub(1) as i64;
        let next = (self.selected as i64 + delta as i64).clamp(0, max) as usize;
        self.cancel_hold();
        self.mouse_over_list = false;
        let changed = next != self.selected;
        self.selected = next;
        self.follow_selection();
        self.animate_highlight_to(next as f32 * ROW_HEIGHT, now);
        changed
    }

    pub fn move_page(&mut self, direction: i32, now: Instant) -> bool {
        self.move_selection(direction * PAGE_STEP as i32, now)
    }

    pub fn wheel_scroll(&mut self, delta_y: f32, now: Instant) -> bool {
        if !delta_y.is_finite() || delta_y == 0.0 {
            return false;
        }
        let old = self.scroll;
        self.scroll = (self.scroll + delta_y).clamp(0.0, self.max_scroll());
        let changed = (self.scroll - old).abs() > 0.001;
        if changed {
            self.hover = None;
            self.mouse_over_list = false;
            if self.highlight_anim.is_some() {
                let current = self.highlight_y(now);
                self.highlight_target = current;
                self.highlight_anim = None;
            }
        }
        changed
    }

    pub fn set_hover(&mut self, index: Option<usize>) -> bool {
        let next = index.filter(|value| *value < self.results.len());
        let changed = next != self.hover || (next.is_none() && self.mouse_over_list);
        self.hover = next;
        self.mouse_over_list = next.is_some();
        changed
    }

    pub fn clear_hover(&mut self) -> bool {
        let changed = self.hover.is_some() || self.mouse_over_list;
        self.hover = None;
        self.mouse_over_list = false;
        self.cancel_mouse_hold();
        changed
    }

    pub fn hover_row_at(&self, y_in_viewport: f32) -> Option<usize> {
        if self.results.is_empty() || y_in_viewport < 0.0 {
            return None;
        }
        let viewport = self.target_list_height();
        if y_in_viewport >= viewport {
            return None;
        }
        let index = ((self.scroll + y_in_viewport) / ROW_HEIGHT).floor() as usize;
        if index < self.results.len() {
            Some(index)
        } else {
            None
        }
    }

    pub fn entry_id(result: &LauncherResult) -> &str {
        if !result.id.is_empty() {
            &result.id
        } else if !result.exec_string.is_empty() {
            &result.exec_string
        } else {
            &result.name
        }
    }

    pub fn is_pinned(&self, result: &LauncherResult) -> bool {
        let id = Self::entry_id(result);
        !id.is_empty() && self.pinned_ids.iter().any(|pinned| pinned == id)
    }

    pub fn result_pinned(&self, index: usize) -> bool {
        self.results
            .get(index)
            .is_some_and(|result| self.is_pinned(result))
    }

    pub fn toggle_pin_target(&self, index: usize) -> Option<String> {
        let id = Self::entry_id(self.results.get(index)?);
        if id.is_empty() {
            None
        } else {
            Some(id.to_string())
        }
    }

    pub fn query_trimmed(&self) -> &str {
        self.editor.text.trim()
    }

    pub fn command_row_visible(&self) -> bool {
        !self.query_trimmed().is_empty() && self.results.is_empty()
    }

    pub fn press_enter(&mut self, now: Instant) -> bool {
        if self.closing {
            return false;
        }
        if self.command_row_visible() {
            self.hold = Some(HoldState {
                index: None,
                source: HoldSource::KbdCmd,
                started_at: now,
                duration: Duration::ZERO,
                fired: false,
                progress: 0.0,
            });
            return true;
        }
        if self.selected >= self.results.len() {
            return false;
        }
        self.hold = Some(HoldState {
            index: Some(self.selected),
            source: HoldSource::Kbd,
            started_at: now,
            duration: Duration::from_millis(KEYBOARD_HOLD_MS),
            fired: false,
            progress: 0.0,
        });
        true
    }

    fn action_for_index(&self, index: usize) -> Option<LauncherAction> {
        if !self.query_trimmed().is_empty() && self.results.is_empty() {
            let command = self.query_trimmed().to_string();
            if command.is_empty() {
                None
            } else {
                Some(LauncherAction::RunCommand(command))
            }
        } else {
            let result = self.results.get(index)?;
            Some(LauncherAction::Launch {
                index,
                id: Self::entry_id(result).to_string(),
            })
        }
    }

    pub fn release_enter(&mut self) -> Option<LauncherAction> {
        let hold = self.hold.take()?;
        match hold.source {
            HoldSource::KbdCmd => {
                let command = self.query_trimmed().to_string();
                if command.is_empty() {
                    None
                } else {
                    Some(LauncherAction::RunCommand(command))
                }
            }
            HoldSource::Kbd => {
                if hold.fired {
                    return None;
                }
                let index = hold.index.unwrap_or(self.selected);
                self.action_for_index(index)
            }
            HoldSource::Mouse => None,
        }
    }

    pub fn mouse_press(&mut self, index: usize, now: Instant) -> bool {
        if self.closing || index >= self.results.len() {
            return false;
        }
        self.hold = Some(HoldState {
            index: Some(index),
            source: HoldSource::Mouse,
            started_at: now,
            duration: Duration::from_millis(MOUSE_HOLD_MS),
            fired: false,
            progress: 0.0,
        });
        true
    }

    pub fn mouse_release(&mut self, index: usize) -> Option<LauncherAction> {
        let hold = self.hold.as_ref()?;
        if hold.source != HoldSource::Mouse {
            return None;
        }
        if hold.index != Some(index) {
            self.cancel_hold();
            return None;
        }
        let hold = self.hold.take()?;
        if hold.fired {
            return None;
        }
        if self.closing || index >= self.results.len() {
            return None;
        }
        let result = &self.results[index];
        Some(LauncherAction::Launch {
            index,
            id: Self::entry_id(result).to_string(),
        })
    }

    pub fn run_command_action(&self) -> Option<LauncherAction> {
        let command = self.query_trimmed().to_string();
        if command.is_empty() {
            None
        } else {
            Some(LauncherAction::RunCommand(command))
        }
    }

    pub fn launch_action(&self, index: usize) -> Option<LauncherAction> {
        let result = self.results.get(index)?;
        Some(LauncherAction::Launch {
            index,
            id: Self::entry_id(result).to_string(),
        })
    }

    pub fn hold_progress(&self, now: Instant) -> f32 {
        self.hold
            .as_ref()
            .map(|hold| hold.progress_at(now))
            .unwrap_or(0.0)
    }

    pub fn hold_progress_visible(&self, now: Instant) -> bool {
        let Some(hold) = self.hold.as_ref() else {
            return false;
        };
        if !matches!(hold.source, HoldSource::Kbd | HoldSource::Mouse) || hold.index.is_none() {
            return false;
        }
        hold.elapsed(now) > Duration::from_millis(HOLD_PROGRESS_DELAY_MS) && hold.progress_at(now) > 0.0
    }

    pub fn hold_index(&self) -> Option<usize> {
        self.hold.as_ref().and_then(|hold| hold.index)
    }

    pub fn hold_fired(&self) -> bool {
        self.hold.as_ref().is_some_and(|hold| hold.fired)
    }

    pub fn tick(&mut self, now: Instant) -> TickOutcome {
        let mut outcome = TickOutcome::default();
        if let Some(deadline) = self.debounce_deadline {
            if now >= deadline {
                self.debounce_deadline = None;
                if self.filter_query != self.editor.text {
                    self.filter_query = self.editor.text.clone();
                    outcome.search = Some(self.filter_query.clone());
                    outcome.redraw = true;
                }
            }
        }
        if let Some(hold) = self.hold.as_mut() {
            if !hold.fired && matches!(hold.source, HoldSource::Kbd | HoldSource::Mouse) {
                if hold.elapsed(now) >= hold.duration {
                    let index = hold.index;
                    hold.fired = true;
                    hold.progress = 1.0;
                    if let Some(index) = index {
                        if index < self.results.len() {
                            let id = Self::entry_id(&self.results[index]).to_string();
                            if !id.is_empty() {
                                self.pending_hold_id = Some(id.clone());
                                outcome.toggle_pin = Some(id);
                            }
                        } else {
                            self.hold = None;
                        }
                    }
                    outcome.redraw = true;
                } else {
                    hold.progress = hold.progress_at(now);
                    outcome.redraw = true;
                }
            }
        }
        let mut deadline: Option<Instant> = None;
        let mut merge = |candidate: Option<Instant>| {
            if let Some(candidate) = candidate {
                deadline = Some(match deadline {
                    Some(current) => current.min(candidate),
                    None => candidate,
                });
            }
        };
        merge(self.debounce_deadline);
        if let Some(hold) = self.hold.as_ref() {
            if !hold.fired && matches!(hold.source, HoldSource::Kbd | HoldSource::Mouse) {
                merge(Some(hold.started_at + hold.duration));
            }
        }
        if let Some(anim) = self.list_height_anim {
            if anim.active(now) {
                outcome.redraw = true;
                merge(Some(anim.end()));
            }
        }
        if let Some(anim) = self.highlight_anim {
            if anim.active(now) {
                outcome.redraw = true;
                merge(Some(anim.end()));
            }
        }
        outcome.deadline = deadline;
        outcome
    }

    pub fn has_active_animation(&self, now: Instant) -> bool {
        self.list_height_anim.is_some_and(|anim| anim.active(now))
            || self.highlight_anim.is_some_and(|anim| anim.active(now))
    }

    pub fn cleanup_animations(&mut self, now: Instant) {
        if self.list_height_anim.is_some_and(|anim| !anim.active(now)) {
            self.list_height = self
                .list_height_anim
                .map(|anim| anim.to)
                .unwrap_or(self.list_height);
            self.list_height_anim = None;
        }
        if self.highlight_anim.is_some_and(|anim| !anim.active(now)) {
            self.highlight_target = self
                .highlight_anim
                .map(|anim| anim.to)
                .unwrap_or(self.highlight_target);
            self.highlight_anim = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Instant {
        Instant::now()
    }

    fn result(id: &str, name: &str) -> LauncherResult {
        LauncherResult {
            id: id.to_string(),
            name: name.to_string(),
            icon: String::new(),
            exec_string: String::new(),
            positions: Vec::new(),
        }
    }

    fn results(count: usize) -> Vec<LauncherResult> {
        (0..count)
            .map(|index| result(&format!("app{index}"), &format!("App {index}")))
            .collect()
    }

    #[test]
    fn text_editor_inserts_edits_and_respects_utf8_boundaries() {
        let mut editor = TextEditor::default();
        assert!(editor.insert_text("až"));
        assert_eq!(editor.text, "až");
        assert_eq!(editor.cursor, 3);
        assert!(editor.insert_text("x"));
        assert_eq!(editor.text, "ažx");
        assert!(editor.move_left(false));
        assert_eq!(editor.cursor, 3);
        assert!(editor.insert_text("\n\tb"));
        assert_eq!(editor.text, "ažbx");
        assert_eq!(editor.cursor, 4);
        assert!(editor.backspace());
        assert_eq!(editor.text, "ažx");
        assert_eq!(editor.cursor, 3);
        assert!(editor.delete());
        assert_eq!(editor.text, "až");
        assert!(!editor.delete());
        assert!(!editor.insert_text("\u{7}"));
        assert!(editor.insert_text("ě"));
        assert_eq!(editor.text, "ažě");
        assert_eq!(editor.cursor, 5);
    }

    #[test]
    fn text_editor_selection_copy_cut_paste() {
        let mut editor = TextEditor::default();
        editor.insert_text("hello world");
        editor.move_home(false);
        assert!(editor.move_right(true));
        assert!(editor.move_right(true));
        assert_eq!(editor.selected_text(), Some("he"));
        assert_eq!(editor.copy(), Some("he".to_string()));
        assert!(editor.move_right(false));
        assert_eq!(editor.cursor, 2);
        assert_eq!(editor.anchor, None);
        editor.select_all();
        assert_eq!(editor.selected_text(), Some("hello world"));
        assert_eq!(editor.cut(), Some("hello world".to_string()));
        assert_eq!(editor.text, "");
        assert_eq!(editor.cursor, 0);
        assert!(editor.insert_text("čau"));
        assert_eq!(editor.text, "čau");
        editor.select_all();
        assert!(editor.insert_text("ahoj"));
        assert_eq!(editor.text, "ahoj");
        editor.select_all();
        assert!(editor.move_left(false));
        assert_eq!(editor.cursor, 0);
        assert_eq!(editor.anchor, None);
        editor.select_all();
        assert!(editor.move_right(false));
        assert_eq!(editor.cursor, 4);
    }

    #[test]
    fn text_editor_index_for_x_uses_character_widths() {
        let editor = TextEditor {
            text: "abcd".to_string(),
            cursor: 0,
            anchor: None,
        };
        let advance = |_ch: char| 10.0;
        assert_eq!(editor.index_for_x(-5.0, advance), 0);
        assert_eq!(editor.index_for_x(4.0, advance), 0);
        assert_eq!(editor.index_for_x(6.0, advance), 1);
        assert_eq!(editor.index_for_x(14.0, advance), 1);
        assert_eq!(editor.index_for_x(16.0, advance), 2);
        assert_eq!(editor.index_for_x(100.0, advance), 4);
    }

    #[test]
    fn debounce_fires_once_at_deadline() {
        let now = base();
        let mut state = LauncherState::new();
        state.open_fresh(now);
        state.results_changed(&results(2), &[], now);
        state.insert_text("fire", now);
        let outcome = state.tick(now + Duration::from_millis(129));
        assert_eq!(outcome.search, None);
        assert_eq!(state.filter_query, "");
        let outcome = state.tick(now + Duration::from_millis(130));
        assert_eq!(outcome.search, Some("fire".to_string()));
        assert_eq!(state.filter_query, "fire");
        let outcome = state.tick(now + Duration::from_millis(200));
        assert_eq!(outcome.search, None);
    }

    #[test]
    fn query_change_cancels_hold_and_resets_selection_and_hover() {
        let now = base();
        let mut state = LauncherState::new();
        state.open_fresh(now);
        state.results_changed(&results(4), &[], now);
        state.move_selection(2, now);
        state.set_hover(Some(1));
        assert!(state.mouse_press(1, now));
        state.insert_text("a", now);
        assert!(state.hold.is_none());
        assert_eq!(state.selected, 0);
        assert_eq!(state.hover, None);
        assert!(!state.mouse_over_list);
        assert_eq!(state.scroll, 0.0);
    }

    #[test]
    fn navigation_clamps_and_ignores_empty_results() {
        let now = base();
        let mut state = LauncherState::new();
        state.open_fresh(now);
        assert!(!state.move_selection(1, now));
        state.results_changed(&results(12), &[], now);
        assert!(!state.move_selection(-5, now));
        assert_eq!(state.selected, 0);
        assert!(state.move_selection(1, now));
        assert_eq!(state.selected, 1);
        assert!(state.move_selection(-1, now));
        assert_eq!(state.selected, 0);
        assert!(state.move_selection(100, now));
        assert_eq!(state.selected, 11);
        assert!(!state.move_selection(1, now));
        assert!(state.move_selection(-4, now));
        assert_eq!(state.selected, 7);
        assert!(state.move_page(1, now));
        assert_eq!(state.selected, 11);
        assert!(state.move_page(-1, now));
        assert_eq!(state.selected, 6);
        assert!(state.move_page(-1, now));
        assert_eq!(state.selected, 1);
        assert!(state.move_page(-1, now));
        assert_eq!(state.selected, 0);
    }

    #[test]
    fn results_change_clamps_selection_hover_and_pending_pin() {
        let now = base();
        let mut state = LauncherState::new();
        state.open_fresh(now);
        state.results_changed(&results(5), &[], now);
        state.move_selection(4, now);
        state.set_hover(Some(4));
        state.results_changed(&results(2), &[], now);
        assert_eq!(state.selected, 1);
        assert_eq!(state.hover, None);
        state.set_query("x", now);
        let updated = results(3);
        state.pending_hold_id = Some("app2".to_string());
        state.hold = Some(HoldState {
            index: None,
            source: HoldSource::Kbd,
            started_at: now,
            duration: Duration::from_millis(1000),
            fired: true,
            progress: 1.0,
        });
        state.results_changed(&updated, &["app2".to_string()], now);
        assert_eq!(state.selected, 2);
        assert_eq!(state.hold.as_ref().and_then(|hold| hold.index), Some(2));
        assert!(state.pending_hold_id.is_none());
        assert!(state.result_pinned(2));
    }

    #[test]
    fn enter_quick_launch_and_hold_to_pin() {
        let now = base();
        let mut state = LauncherState::new();
        state.open_fresh(now);
        state.results_changed(&results(2), &[], now);
        assert!(state.press_enter(now));
        let outcome = state.tick(now + Duration::from_millis(999));
        assert_eq!(outcome.toggle_pin, None);
        assert!(outcome.redraw);
        let action = state.release_enter();
        assert_eq!(
            action,
            Some(LauncherAction::Launch {
                index: 0,
                id: "app0".to_string(),
            })
        );
        assert!(state.press_enter(now));
        let outcome = state.tick(now + Duration::from_millis(1000));
        assert_eq!(outcome.toggle_pin, Some("app0".to_string()));
        assert_eq!(state.pending_hold_id, Some("app0".to_string()));
        assert!(state.hold_fired());
        assert_eq!(state.release_enter(), None);
        assert!(state.hold.is_none());
        assert!(state.pending_hold_id.is_some());
    }

    #[test]
    fn command_row_arms_on_enter_and_runs_on_release() {
        let now = base();
        let mut state = LauncherState::new();
        state.open_fresh(now);
        assert!(!state.command_row_visible());
        state.set_query("  kitty -e  ", now);
        assert!(state.command_row_visible());
        assert!(state.press_enter(now));
        assert_eq!(
            state.hold.as_ref().map(|hold| hold.source),
            Some(HoldSource::KbdCmd)
        );
        let outcome = state.tick(now + Duration::from_millis(2000));
        assert_eq!(outcome.toggle_pin, None);
        let action = state.release_enter();
        assert_eq!(
            action,
            Some(LauncherAction::RunCommand("kitty -e".to_string()))
        );
        assert!(state.hold.is_none());
        state.set_query("   ", now);
        assert!(!state.command_row_visible());
    }

    #[test]
    fn mouse_hold_click_release_after_fire_and_cancel() {
        let now = base();
        let mut state = LauncherState::new();
        state.open_fresh(now);
        state.results_changed(&results(3), &[], now);
        assert!(!state.mouse_press(9, now));
        assert!(state.mouse_press(1, now));
        let action = state.mouse_release(1);
        assert_eq!(
            action,
            Some(LauncherAction::Launch {
                index: 1,
                id: "app1".to_string(),
            })
        );
        assert!(state.mouse_press(1, now));
        assert_eq!(state.mouse_release(2), None);
        assert!(state.hold.is_none());
        assert!(state.mouse_press(2, now));
        assert!(!state.hold_progress_visible(now + Duration::from_millis(150)));
        assert!(state.hold_progress_visible(now + Duration::from_millis(151)));
        let outcome = state.tick(now + Duration::from_millis(800));
        assert_eq!(outcome.toggle_pin, Some("app2".to_string()));
        assert_eq!(state.mouse_release(2), None);
        assert!(state.mouse_press(0, now));
        state.clear_hover();
        assert!(state.hold.is_none());
    }

    #[test]
    fn scroll_clamps_and_follows_selection() {
        let now = base();
        let mut state = LauncherState::new();
        state.open_fresh(now);
        state.results_changed(&results(20), &[], now);
        assert_eq!(state.max_scroll(), 5.0 * ROW_HEIGHT);
        assert!(state.wheel_scroll(10000.0, now));
        assert_eq!(state.scroll, 5.0 * ROW_HEIGHT);
        assert!(!state.wheel_scroll(10.0, now));
        assert!(state.wheel_scroll(-10000.0, now));
        assert_eq!(state.scroll, 0.0);
        state.move_selection(15, now);
        assert!((state.scroll - (16.0 * ROW_HEIGHT - 15.0 * ROW_HEIGHT)).abs() < 0.01);
        state.move_selection(-15, now);
        assert_eq!(state.scroll, 0.0);
        state.move_selection(1, now);
        assert_eq!(state.scroll, 0.0);
        state.move_selection(14, now);
        assert_eq!(state.scroll, ROW_HEIGHT);
        state.move_selection(1, now);
        assert_eq!(state.scroll, 2.0 * ROW_HEIGHT);
    }

    #[test]
    fn list_height_and_highlight_animate() {
        let now = base();
        let mut state = LauncherState::new();
        state.open_fresh(now);
        state.results_changed(&results(3), &[], now);
        let anim = state.list_height_anim.unwrap();
        assert_eq!(state.current_list_height(now), 0.0);
        let halfway = state.current_list_height(now + Duration::from_millis(35));
        assert!(halfway > 0.0 && halfway < 84.0);
        assert_eq!(state.current_list_height(now + Duration::from_millis(70)), 84.0);
        assert!(animate_done(anim, now));
        state.move_selection(1, now);
        let anim = state.highlight_anim.unwrap();
        assert_eq!(state.highlight_y(now), 0.0);
        let mid = state.highlight_y(now + Duration::from_millis(60));
        assert!(mid > 0.0 && mid < ROW_HEIGHT);
        assert_eq!(state.highlight_y(now + Duration::from_millis(120)), ROW_HEIGHT);
        assert!(animate_done(anim, now));
        state.results_changed(&[], &[], now);
        assert_eq!(state.current_list_height(now + Duration::from_millis(70)), 0.0);
    }

    fn animate_done(anim: FloatAnim, now: Instant) -> bool {
        !anim.active(now + anim.duration)
    }

    #[test]
    fn entry_id_fallback_and_pin_lookup() {
        let mut state = LauncherState::new();
        let mut entry = result("", "Name");
        assert_eq!(LauncherState::entry_id(&entry), "Name");
        entry.exec_string = "exec".to_string();
        assert_eq!(LauncherState::entry_id(&entry), "exec");
        entry.id = "id".to_string();
        assert_eq!(LauncherState::entry_id(&entry), "id");
        entry.id.clear();
        entry.exec_string.clear();
        entry.name.clear();
        assert_eq!(LauncherState::entry_id(&entry), "");
        state.results = vec![result("pinned", "Pinned"), result("", "Name")];
        state.pinned_ids = vec!["pinned".to_string(), "Name".to_string()];
        assert!(state.result_pinned(0));
        assert!(state.result_pinned(1));
        assert_eq!(state.toggle_pin_target(0), Some("pinned".to_string()));
        assert_eq!(state.toggle_pin_target(1), Some("Name".to_string()));
        assert_eq!(state.toggle_pin_target(9), None);
    }

    #[test]
    fn tick_returns_nearest_deadline_and_idle_has_none() {
        let now = base();
        let mut state = LauncherState::new();
        state.open_fresh(now);
        let outcome = state.tick(now);
        assert!(!outcome.redraw);
        assert_eq!(outcome.deadline, None);
        state.results_changed(&results(2), &[], now);
        state.tick(now + Duration::from_millis(LIST_HEIGHT_ANIM_MS));
        let now = now + Duration::from_millis(LIST_HEIGHT_ANIM_MS);
        state.set_query("a", now);
        let outcome = state.tick(now);
        assert_eq!(
            outcome.deadline,
            Some(now + Duration::from_millis(SEARCH_DEBOUNCE_MS))
        );
        state.press_enter(now);
        let outcome = state.tick(now);
        assert_eq!(
            outcome.deadline,
            Some(now + Duration::from_millis(SEARCH_DEBOUNCE_MS))
        );
        state.tick(now + Duration::from_millis(70));
        let outcome = state.tick(now + Duration::from_millis(130));
        assert_eq!(outcome.search, Some("a".to_string()));
        let outcome = state.tick(now + Duration::from_millis(130));
        assert_eq!(
            outcome.deadline,
            Some(now + Duration::from_millis(KEYBOARD_HOLD_MS))
        );
    }
}
