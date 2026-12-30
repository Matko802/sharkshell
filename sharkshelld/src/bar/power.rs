use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::bar::draw::Painter;
use crate::bar::lock::input::Rect;
use crate::bar::model::{Color, Theme};

pub const TILE: f32 = 112.0;
pub const TILE_SPACING: f32 = 8.0;
pub const CARD_PADDING: f32 = 16.0;
pub const OPEN_Y: f32 = 36.0;
pub const ANIM_DURATION: Duration = Duration::from_millis(170);
const HIDDEN_GAP: f32 = 250.0;

pub const LOGOUT_SCRIPT: &str = "if command -v niri >/dev/null 2>&1; then niri msg action quit --skip-confirmation; elif command -v mmsg >/dev/null 2>&1; then mmsg dispatch quit 2>/dev/null; elif command -v loginctl >/dev/null 2>&1; then loginctl terminate-user \"\" 2>/dev/null; elif command -v systemctl >/dev/null 2>&1; then systemctl --user exit 2>/dev/null; fi";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerKind {
    Lock,
    Hibernate,
    Logout,
    Reboot,
    Shutdown,
    Suspend,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerEntry {
    pub kind: PowerKind,
    pub name: &'static str,
    pub icon: &'static str,
}

const ALL_ENTRIES: [PowerEntry; 6] = [
    PowerEntry { kind: PowerKind::Lock, name: "Lock", icon: "lock" },
    PowerEntry { kind: PowerKind::Hibernate, name: "Hibernate", icon: "hibernate" },
    PowerEntry { kind: PowerKind::Logout, name: "Log out", icon: "logout" },
    PowerEntry { kind: PowerKind::Reboot, name: "Reboot", icon: "reboot" },
    PowerEntry { kind: PowerKind::Shutdown, name: "Shutdown", icon: "shutdown" },
    PowerEntry { kind: PowerKind::Suspend, name: "Suspend", icon: "suspend" },
];

pub fn entries(can_hibernate: bool) -> Vec<PowerEntry> {
    ALL_ENTRIES
        .iter()
        .copied()
        .filter(|entry| can_hibernate || entry.kind != PowerKind::Hibernate)
        .collect()
}

pub fn can_hibernate_from_meminfo(text: &str) -> bool {
    let mut mem = 0u64;
    let mut swap = 0u64;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else {
            continue;
        };
        let Some(value) = parts.next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        if key == "MemTotal:" {
            mem = value;
        } else if key == "SwapTotal:" {
            swap = value;
        }
    }
    mem == 0 || swap >= mem
}

pub fn detect_can_hibernate() -> bool {
    fs::read_to_string("/proc/meminfo")
        .map(|text| can_hibernate_from_meminfo(&text))
        .unwrap_or(true)
}

pub fn command(kind: PowerKind) -> Command {
    let mut command = Command::new("sh");
    let script = match kind {
        PowerKind::Lock => "sharkshell ipc call lock lock",
        PowerKind::Hibernate => "systemctl hibernate",
        PowerKind::Logout => LOGOUT_SCRIPT,
        PowerKind::Reboot => "systemctl reboot",
        PowerKind::Shutdown => "systemctl poweroff",
        PowerKind::Suspend => "sharkshell ipc call lock lock; systemctl suspend -i",
    };
    command.arg("-c").arg(script);
    command
}

pub fn card_width(entry_count: usize) -> f32 {
    if entry_count == 0 {
        return 2.0 * CARD_PADDING;
    }
    entry_count as f32 * TILE
        + (entry_count.saturating_sub(1)) as f32 * TILE_SPACING
        + 2.0 * CARD_PADDING
}

pub fn card_height() -> f32 {
    TILE + 2.0 * CARD_PADDING
}

pub fn card_rect(output_width: f32, entry_count: usize, y: f32) -> Rect {
    let w = card_width(entry_count);
    let x = ((output_width - w) / 2.0).max(0.0);
    Rect::new(x, y, w, card_height())
}

pub fn tile_rect(card: Rect, index: usize) -> Rect {
    Rect::new(
        card.x + CARD_PADDING + index as f32 * (TILE + TILE_SPACING),
        card.y + CARD_PADDING,
        TILE,
        TILE,
    )
}

pub fn hit(card: Rect, entry_count: usize, x: f32, y: f32) -> Option<usize> {
    if !card.contains(x, y) {
        return None;
    }
    (0..entry_count).find(|index| tile_rect(card, *index).contains(x, y))
}

pub fn outside_click(card: Rect, x: f32, y: f32) -> bool {
    !card.contains(x, y)
}

fn fade(color: Color, opacity: f32) -> Color {
    Color {
        a: (color.a as f32 * opacity.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8,
        ..color
    }
}

pub(crate) fn draw_power_menu(
    painter: &mut Painter<'_>,
    power: &PowerMenu,
    output_width: f32,
    now: Instant,
    theme: &Theme,
) {
    let opacity = power.opacity(now);
    if opacity <= 0.001 || power.entries().is_empty() {
        return;
    }
    let card = card_rect(output_width, power.entries().len(), power.y(now));
    draw_power_card(painter, power, card, opacity, theme);
}

pub(crate) fn draw_power_card(
    painter: &mut Painter<'_>,
    power: &PowerMenu,
    card: Rect,
    opacity: f32,
    theme: &Theme,
) {
    let entries = power.entries();
    if opacity <= 0.001 || entries.is_empty() {
        return;
    }
    let cat = |c: Color| fade(c, opacity);
    let radius = theme.shape_extra_large();
    let card_bg = theme.surface_container_low.with_alpha(theme.surface_alpha());
    painter.fill_rrect(card.x, card.y, card.w, card.h, radius, cat(card_bg));
    let hairline = 1.0 / painter.scale().max(0.01);
    painter.stroke_rrect(
        card.x,
        card.y,
        card.w,
        card.h,
        radius,
        hairline,
        cat(theme.primary),
    );
    for (index, entry) in entries.iter().enumerate() {
        let tile = tile_rect(card, index);
        let active = power.selected == index || power.hover == Some(index);
        let bg = if active {
            theme.secondary_container
        } else {
            theme.surface_container.with_alpha(theme.surface_alpha())
        };
        let fg = if active {
            theme.on_secondary_container
        } else {
            theme.on_surface
        };
        let tile_radius = theme.shape_large();
        painter.fill_rrect(tile.x, tile.y, tile.w, tile.h, tile_radius, cat(bg));
        let border = if active {
            theme.outline
        } else {
            theme.outline_variant_role
        };
        painter.stroke_rrect(tile.x, tile.y, tile.w, tile.h, tile_radius, 1.0, cat(border));
        let cx = tile.x + tile.w / 2.0;
        let icon_cy = tile.y + tile.h / 2.0 - 8.0;
        painter.draw_material_icon(entry.icon, cx, icon_cy, 34.0, cat(fg));
        let label_cy = icon_cy + 17.0 + 8.0 + 5.0;
        let letter_spacing = 2.0;
        let char_widths: Vec<f32> = entry
            .name
            .chars()
            .map(|ch| {
                let mut buf = [0u8; 4];
                let s = ch.encode_utf8(&mut buf);
                painter.text_width(s, 10.0)
            })
            .collect();
        let total: f32 = char_widths.iter().sum::<f32>()
            + letter_spacing * entry.name.chars().count().saturating_sub(1) as f32;
        let mut x = cx - total / 2.0;
        for (ch, w) in entry.name.chars().zip(char_widths.iter()) {
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            painter.draw_text_left(s, x, label_cy + 5.0, 10.0, cat(fg));
            x += w + letter_spacing;
        }
    }
}

fn out_cubic(progress: f32) -> f32 {
    let u = progress.clamp(0.0, 1.0);
    1.0 - (1.0 - u).powi(3)
}

fn out_expo(progress: f32) -> f32 {
    let u = progress.clamp(0.0, 1.0);
    if u >= 1.0 {
        1.0
    } else {
        1.0 - 2.0_f32.powf(-10.0 * u)
    }
}

fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

#[derive(Clone, Copy, Debug)]
struct Anim {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
}

impl Anim {
    fn fixed(value: f32, now: Instant) -> Self {
        Anim { from: value, to: value, start: now, duration: Duration::ZERO }
    }

    fn eval(&self, now: Instant, easing: fn(f32) -> f32) -> f32 {
        if self.duration.is_zero() {
            return self.to;
        }
        let progress = now
            .saturating_duration_since(self.start)
            .as_secs_f32()
            / self.duration.as_secs_f32();
        lerp(self.from, self.to, easing(progress))
    }

    fn retarget(&mut self, to: f32, now: Instant, duration: Duration, easing: fn(f32) -> f32) {
        self.from = self.eval(now, easing);
        self.to = to;
        self.start = now;
        self.duration = duration;
    }

    fn active(&self, now: Instant) -> bool {
        !self.duration.is_zero()
            && now < self.start + self.duration
            && (self.to - self.from).abs() > 0.0001
    }

    fn end(&self) -> Instant {
        self.start + self.duration
    }
}

#[derive(Clone, Debug)]
pub struct PowerMenu {
    pub can_hibernate: bool,
    pub selected: usize,
    pub hover: Option<usize>,
    open: bool,
    y: Anim,
    opacity: Anim,
    last_now: Instant,
}

impl Default for PowerMenu {
    fn default() -> Self {
        let now = Instant::now();
        PowerMenu {
            can_hibernate: true,
            selected: 0,
            hover: None,
            open: false,
            y: Anim::fixed(0.0, now),
            opacity: Anim::fixed(0.0, now),
            last_now: now,
        }
    }
}

impl PowerMenu {
    pub fn visible(&self) -> bool {
        self.open
    }

    pub fn sync(&mut self, open: bool, pending: bool, now: Instant) {
        self.last_now = now;
        if open && !self.open {
            self.selected = 0;
            self.hover = None;
            self.can_hibernate = detect_can_hibernate();
        }
        let target_open = open || pending;
        if target_open {
            if !self.open {
                self.open = true;
                let hidden = self.hidden_y();
                self.y = Anim::fixed(hidden, now);
                self.opacity = Anim::fixed(0.0, now);
            }
            let target_y = if open { OPEN_Y } else { self.hidden_y() };
            let target_opacity = if open { 1.0 } else { 0.0 };
            if (self.y.to - target_y).abs() > 0.001 {
                self.y.retarget(target_y, now, ANIM_DURATION, out_expo);
            }
            if (self.opacity.to - target_opacity).abs() > 0.001 {
                self.opacity.retarget(target_opacity, now, ANIM_DURATION, out_cubic);
            }
        } else if self.open {
            self.open = false;
            self.hover = None;
            self.y = Anim::fixed(self.hidden_y(), now);
            self.opacity = Anim::fixed(0.0, now);
        }
    }

    fn hidden_y(&self) -> f32 {
        -(card_height() + HIDDEN_GAP)
    }

    pub fn y(&self, now: Instant) -> f32 {
        self.y.eval(now, out_expo)
    }

    pub fn opacity(&self, now: Instant) -> f32 {
        self.opacity.eval(now, out_cubic).clamp(0.0, 1.0)
    }

    pub fn animating(&self, now: Instant) -> bool {
        self.open && (self.y.active(now) || self.opacity.active(now))
    }

    pub fn next_deadline(&self, now: Instant) -> Option<Instant> {
        if !self.open {
            return None;
        }
        let mut deadline: Option<Instant> = None;
        for anim in [&self.y, &self.opacity] {
            if anim.active(now) {
                let end = anim.end();
                deadline = Some(deadline.map_or(end, |current: Instant| current.min(end)));
            }
        }
        deadline
    }

    pub fn entries(&self) -> Vec<PowerEntry> {
        entries(self.can_hibernate)
    }

    pub fn move_selection(&mut self, step: i32) {
        let count = self.entries().len();
        if count == 0 {
            self.selected = 0;
            return;
        }
        let next = self.selected as i32 + step;
        self.selected = next.clamp(0, count as i32 - 1) as usize;
    }

    pub fn select_hover(&mut self, index: Option<usize>) {
        if let Some(index) = index {
            let count = self.entries().len();
            if index < count {
                self.hover = Some(index);
                self.selected = index;
            }
        } else {
            self.hover = None;
        }
    }

    pub fn activate_selected(&mut self) -> Option<PowerKind> {
        let entries = self.entries();
        let entry = entries.get(self.selected)?;
        Some(entry.kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_swap_gate_matches_qml() {
        assert!(can_hibernate_from_meminfo("MemTotal: 1000 kB\nSwapTotal: 1000 kB\n"));
        assert!(!can_hibernate_from_meminfo("MemTotal: 1000 kB\nSwapTotal: 999 kB\n"));
        assert!(!can_hibernate_from_meminfo("MemTotal: 1000 kB\n"));
        assert!(can_hibernate_from_meminfo("garbage"));
    }

    #[test]
    fn entries_filter_hibernate_and_keep_order() {
        let all = entries(true);
        assert_eq!(
            all.iter().map(|e| e.name).collect::<Vec<_>>(),
            vec!["Lock", "Hibernate", "Log out", "Reboot", "Shutdown", "Suspend"]
        );
        let no_hib = entries(false);
        assert_eq!(no_hib.len(), 5);
        assert!(no_hib.iter().all(|e| e.kind != PowerKind::Hibernate));
    }

    #[test]
    fn command_mapping_matches_qml() {
        let arg = |kind| {
            command(kind)
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(arg(PowerKind::Lock), vec!["-c", "sharkshell ipc call lock lock"]);
        assert_eq!(arg(PowerKind::Hibernate), vec!["-c", "systemctl hibernate"]);
        assert_eq!(arg(PowerKind::Logout), vec!["-c", LOGOUT_SCRIPT]);
        assert_eq!(arg(PowerKind::Reboot), vec!["-c", "systemctl reboot"]);
        assert_eq!(arg(PowerKind::Shutdown), vec!["-c", "systemctl poweroff"]);
        assert_eq!(
            arg(PowerKind::Suspend),
            vec!["-c", "sharkshell ipc call lock lock; systemctl suspend -i"]
        );
    }

    #[test]
    fn geometry_and_hit_testing_center_tiles() {
        let card = card_rect(1920.0, 6, 36.0);
        assert_eq!(card.w, 6.0 * 112.0 + 5.0 * 8.0 + 32.0);
        assert_eq!(card.h, 144.0);
        assert_eq!(card.y, 36.0);
        assert!((card.x - (1920.0 - card.w) / 2.0).abs() < 0.001);
        let first = tile_rect(card, 0);
        let last = tile_rect(card, 5);
        assert_eq!(first.x, card.x + 16.0);
        assert_eq!(first.y, card.y + 16.0);
        assert_eq!(last.right() + 16.0, card.right());
        assert_eq!(hit(card, 6, first.x + 1.0, first.y + 1.0), Some(0));
        assert_eq!(hit(card, 6, last.x + 1.0, last.y + 1.0), Some(5));
        assert_eq!(hit(card, 6, card.x + 1.0, card.y + 1.0), None);
        assert!(!outside_click(card, first.x, first.y));
        assert!(outside_click(card, 0.0, 0.0));
    }

    #[test]
    fn selection_clamps_and_activate_returns_entry() {
        let mut menu = PowerMenu::default();
        assert_eq!(menu.activate_selected(), Some(PowerKind::Lock));
        menu.move_selection(-1);
        assert_eq!(menu.selected, 0);
        menu.move_selection(100);
        assert_eq!(menu.selected, 5);
        assert_eq!(menu.activate_selected(), Some(PowerKind::Suspend));
        menu.select_hover(Some(2));
        assert_eq!(menu.selected, 2);
        assert_eq!(menu.activate_selected(), Some(PowerKind::Logout));
        menu.can_hibernate = false;
        assert_eq!(menu.entries().len(), 5);
        menu.move_selection(100);
        assert_eq!(menu.selected, 4);
        assert_eq!(menu.activate_selected(), Some(PowerKind::Suspend));
    }

    #[test]
    fn open_close_animation_follows_170ms_and_pending_close() {
        let t0 = Instant::now();
        let mut menu = PowerMenu::default();
        menu.sync(true, false, t0);
        assert!(menu.visible());
        assert!(menu.animating(t0));
        assert!(menu.y(t0) < 0.0);
        assert!(menu.opacity(t0) < 0.01);
        let mid = t0 + Duration::from_millis(85);
        assert!(menu.y(mid) < OPEN_Y);
        assert!(menu.opacity(mid) > 0.0 && menu.opacity(mid) < 1.0);
        let done = t0 + ANIM_DURATION;
        assert!((menu.y(done) - OPEN_Y).abs() < 0.001);
        assert!((menu.opacity(done) - 1.0).abs() < 0.001);
        assert!(!menu.animating(done));
        assert!(menu.next_deadline(done).is_none());
        menu.sync(false, true, done);
        assert!(menu.visible());
        assert!(menu.animating(done));
        let closed = done + ANIM_DURATION;
        assert!(menu.y(closed) < 0.0);
        assert!(menu.opacity(closed) < 0.001);
        assert!(menu.visible());
        menu.sync(false, false, closed);
        assert!(!menu.visible());
        assert!(!menu.animating(closed));
    }
}
