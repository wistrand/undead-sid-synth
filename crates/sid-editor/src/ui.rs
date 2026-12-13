//! The editor without a window: what a pointer or key event does to the panel, and the
//! picture that results.
//!
//! Whoever owns the window feeds events in and copies pixels out: `window.rs` for the
//! plugin and the standalone player, the wasm build for a web page. Nothing here knows
//! about either, or reads a clock: the caller passes the time of a press.

use std::sync::Arc;

/// A physical key, named as the web's `KeyboardEvent.code` names it.
pub use keyboard_types::Code;
use sid_draw::{Canvas, Scale};

use crate::monitor::{Frame, Monitor};
use crate::panel::{Kind, Panel, BG, SCOPE_HALF};
use crate::{EditorParams, Gesture, Shared, HEIGHT, WIDTH};

/// Logical pixels of vertical drag for a knob's full range.
const DRAG_RANGE: f64 = 200.0;
/// A knob with few steps turns faster: never more than this many pixels per step, so the
/// first step comes after half of it and the knob does not feel stuck.
const STEP_PIXELS: f64 = 8.0;
/// With Shift held the same drag moves a tenth as far.
const FINE: f64 = 0.1;
/// Two presses on a knob within this many milliseconds reset it.
const DOUBLE_CLICK_MS: u64 = 400;

/// Computer keys that play notes, by physical position, with their semitone above the
/// base C: the two-row piano layout trackers use. The bottom row starts at Z, the top row
/// an octave higher at Q.
#[rustfmt::skip]
const NOTE_KEYS: [(Code, u8); 34] = [
    (Code::KeyZ, 0), (Code::KeyS, 1), (Code::KeyX, 2), (Code::KeyD, 3), (Code::KeyC, 4), (Code::KeyV, 5), (Code::KeyG, 6),
    (Code::KeyB, 7), (Code::KeyH, 8), (Code::KeyN, 9), (Code::KeyJ, 10), (Code::KeyM, 11), (Code::Comma, 12), (Code::KeyL, 13),
    (Code::Period, 14), (Code::Semicolon, 15), (Code::Slash, 16),
    (Code::KeyQ, 12), (Code::Digit2, 13), (Code::KeyW, 14), (Code::Digit3, 15), (Code::KeyE, 16), (Code::KeyR, 17),
    (Code::Digit5, 18), (Code::KeyT, 19), (Code::Digit6, 20), (Code::KeyY, 21), (Code::Digit7, 22), (Code::KeyU, 23),
    (Code::KeyI, 24), (Code::Digit9, 25), (Code::KeyO, 26), (Code::Digit0, 27), (Code::KeyP, 28),
];
/// The note Z plays at first: C3.
const BASE_NOTE: u8 = 48;
const HIGHEST_BASE: u8 = 96;
/// The most computer keys held at once. More than any keyboard reports.
const MAX_TYPED: usize = 16;

struct Drag {
    control: usize,
    /// The unsnapped position, so slow drags across a stepped parameter still add up.
    value: f64,
}

pub struct Ui {
    shared: Arc<Shared>,
    panel: Panel,
    monitor: Option<Arc<Monitor>>,
    width: u32,
    height: u32,
    /// The static part of the panel at the current size, drawn once.
    backdrop: Vec<u32>,
    /// The frame being drawn, the same size.
    scratch: Vec<u32>,
    /// Last pointer position, in device pixels.
    pointer: (f64, f64),
    hover: Option<usize>,
    drag: Option<Drag>,
    /// When the last press on a knob was, in the caller's milliseconds, and on which.
    last_press: Option<(u64, usize)>,
    /// The monitor picture taken at the last tick.
    frame: Option<Frame>,
    /// Whether the left button is down. While it is, losing keyboard focus ends nothing.
    button_down: bool,
    /// The keyboard key the pointer holds down.
    key: Option<u8>,
    /// Computer keys held down: their semitone in [NOTE_KEYS] and the note each started.
    typed: Vec<(u8, u8)>,
    /// The note the Z key plays; moved an octave at a time with minus and equals.
    base: u8,
    /// A digest of what the last frame showed, to redraw only on change.
    drawn: Option<u64>,
}

/// The one scale both painting and hit testing use: the largest at which the panel fits.
fn scale(width: u32, height: u32) -> Scale {
    Scale::from_factor(factor(width, height))
}

/// The panel's size in device pixels and where its top left goes, for a window size.
fn placement(width: u32, height: u32) -> (usize, usize, usize, usize) {
    let scale = scale(width, height);
    let pw = (scale.device(WIDTH as i32).max(1) as u32).min(width.max(1)) as usize;
    let ph = (scale.device(HEIGHT as i32).max(1) as u32).min(height.max(1)) as usize;
    (pw, ph, (width as usize).saturating_sub(pw) / 2, (height as usize).saturating_sub(ph) / 2)
}

fn factor(width: u32, height: u32) -> f64 {
    (width as f64 / WIDTH as f64).min(height as f64 / HEIGHT as f64).max(0.01)
}

impl Ui {
    /// `width` and `height` are the window's size in device pixels. Without a `monitor`
    /// the scope stays empty and the keyboards play nothing.
    pub fn new(shared: Arc<Shared>, params: EditorParams, monitor: Option<Arc<Monitor>>, width: u32, height: u32) -> Ui {
        Ui {
            shared,
            panel: Panel::new(params),
            monitor,
            width,
            height,
            backdrop: Vec::new(),
            scratch: Vec::new(),
            pointer: (0.0, 0.0),
            hover: None,
            drag: None,
            last_press: None,
            frame: None,
            button_down: false,
            key: None,
            typed: Vec::with_capacity(MAX_TYPED),
            base: BASE_NOTE,
            drawn: None,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
        self.backdrop = Vec::new();
        self.drawn = None;
    }

    /// Takes the newest monitor picture. Call at the frame rate, then ask [Ui::stale].
    pub fn tick(&mut self) {
        self.frame = self.monitor.as_ref().map(|monitor| monitor.frame(SCOPE_HALF));
    }

    /// Whether the picture differs from the one last drawn: host automation, the user's
    /// own edits, or a new monitor picture. Silence costs no redraws.
    pub fn stale(&self) -> bool {
        self.drawn != Some(self.digest())
    }

    /// Draws the window into `target`, `0x00RRGGBB` per pixel, row by row. Returns false
    /// and draws nothing if `target` is smaller than the window.
    pub fn draw(&mut self, target: &mut [u32]) -> bool {
        let (width, height) = (self.width as usize, self.height as usize);
        if target.len() < width * height {
            return false;
        }
        let scale = scale(self.width, self.height);
        self.drawn = Some(self.digest());

        // The panel is drawn at its own size and placed in the middle of the window.
        let (pw, ph, left, top) = placement(self.width, self.height);
        if self.backdrop.len() != pw * ph {
            self.backdrop = vec![0; pw * ph];
            self.scratch = vec![0; pw * ph];
            self.panel.draw_static(&mut Canvas::new(&mut self.backdrop, pw, ph, scale));
        }
        self.scratch.copy_from_slice(&self.backdrop);
        let active = self.drag.as_ref().map(|d| d.control).or(self.hover);
        let shared = &self.shared;
        let value = |param: usize| shared.value(param);
        let patch = self.panel.current_patch(shared.patch(), &value);
        self.panel.draw_dynamic(&mut Canvas::new(&mut self.scratch, pw, ph, scale), &value, active, self.frame.as_ref(), self.key, patch, Some(self.base));

        target[..width * height].fill(BG);
        for (row, line) in self.scratch.chunks_exact(pw).enumerate() {
            let at = (top + row) * width + left;
            target[at..at + pw].copy_from_slice(line);
        }
        true
    }

    /// The pointer moved to a position in device pixels. `fine` is the Shift key.
    pub fn pointer_moved(&mut self, x: f64, y: f64, fine: bool) {
        let previous = self.pointer;
        self.pointer = (x, y);
        match self.drag.as_ref().map(|drag| (drag.control, drag.value)) {
            Some((control, from)) => {
                let moved = (previous.1 - y) / factor(self.width, self.height) / self.drag_range(control);
                let value = (from + if fine { moved * FINE } else { moved }).clamp(0.0, 1.0);
                if let Some(drag) = self.drag.as_mut() {
                    drag.value = value;
                }
                self.set(self.panel.controls[control].param, value);
            }
            None => {
                self.hover = self.hit();
                // Sliding along the keyboard with the button down plays each key.
                if self.key.is_some() {
                    if let Some(key) = self.logical().and_then(|(x, y)| self.panel.key_at(x, y)) {
                        self.set_key(Some(key));
                    }
                }
            }
        }
    }

    pub fn pointer_left(&mut self) {
        self.hover = None;
    }

    /// The left button went down or up at the last pointer position. `now_ms` is any
    /// clock in milliseconds that does not go backwards; it times double-clicks.
    pub fn button(&mut self, down: bool, now_ms: u64) {
        self.button_down = down;
        if down {
            self.press(now_ms);
        } else {
            self.end_drag();
        }
    }

    /// Keyboard focus went elsewhere. Typed notes end, since their key-up would never
    /// arrive. A drag or a held key of the strip goes on while the button is down: inside
    /// a host, the click that starts a drag also makes the host move focus, and ending
    /// the drag on that made knobs fail to grab. The release ends it.
    pub fn focus_lost(&mut self) {
        if !self.button_down {
            self.end_drag();
        }
        self.release_typed();
    }

    /// The window is going: nothing outlives it.
    pub fn closing(&mut self) {
        self.button_down = false;
        self.end_drag();
        self.release_typed();
    }

    /// A computer key went down or up. Returns whether the editor used it; anything else
    /// belongs to the host or the page, so its shortcuts keep working. `plain` is false
    /// while Ctrl, Alt or the meta key is held.
    pub fn key(&mut self, code: Code, down: bool, repeat: bool, plain: bool) -> bool {
        if let Some((_, semitone)) = NOTE_KEYS.iter().find(|(key, _)| *key == code) {
            if !down {
                // Always release, whatever modifier is held by now.
                let Some(at) = self.typed.iter().position(|(held, _)| held == semitone) else {
                    return false;
                };
                let (_, note) = self.typed.swap_remove(at);
                if let Some(monitor) = &self.monitor {
                    // Unless the pointer holds the same key on the strip.
                    if self.key != Some(note) {
                        monitor.set_key(note, false);
                    }
                }
                return true;
            }
            if !plain {
                return false;
            }
            let note = self.base + semitone;
            if !repeat && note <= 127 && !self.typed.iter().any(|(held, _)| held == semitone) && self.typed.len() < MAX_TYPED {
                self.typed.push((*semitone, note));
                if let Some(monitor) = &self.monitor {
                    monitor.set_key(note, true);
                }
            }
            return true;
        }
        if plain && matches!(code, Code::Minus | Code::Equal) {
            if down {
                self.base = if code == Code::Minus { self.base.saturating_sub(12) } else { (self.base + 12).min(HIGHEST_BASE) };
            }
            return true;
        }
        false
    }

    /// Everything a frame depends on, folded into one number.
    fn digest(&self) -> u64 {
        let mut digest = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |word: u64| digest = (digest ^ word).wrapping_mul(0x0000_0100_0000_01b3);
        for index in 0..self.panel.params.infos.len() {
            mix(self.shared.value(index).to_bits());
        }
        mix(self.drag.as_ref().map(|d| d.control).or(self.hover).map_or(u64::MAX, |i| i as u64));
        mix(self.key.map_or(u64::MAX, u64::from));
        mix(self.shared.patch() as u64);
        mix(self.base as u64);
        if let Some(frame) = &self.frame {
            for (low, high) in frame.scope {
                mix((low as u8 as u64) << 8 | high as u8 as u64);
            }
            mix(u32::from_le_bytes([frame.envelopes[0], frame.envelopes[1], frame.envelopes[2], 0]) as u64);
            mix(u32::from_le_bytes([frame.notes[0], frame.notes[1], frame.notes[2], 0]) as u64);
        }
        digest
    }

    fn hit(&self) -> Option<usize> {
        let (x, y) = self.logical()?;
        self.panel.hit(x, y)
    }

    /// The pointer position in the panel's logical pixels, if it is over the panel.
    fn logical(&self) -> Option<(i32, i32)> {
        let scale = scale(self.width, self.height);
        let (pw, ph, left, top) = placement(self.width, self.height);
        let (x, y) = (self.pointer.0 as i32 - left as i32, self.pointer.1 as i32 - top as i32);
        if x < 0 || y < 0 || x >= pw as i32 || y >= ph as i32 {
            return None;
        }
        Some((scale.logical(x), scale.logical(y)))
    }

    /// Presses `key` on the on-screen keyboard and releases the one held before.
    fn set_key(&mut self, key: Option<u8>) {
        if self.key == key {
            return;
        }
        if let Some(monitor) = &self.monitor {
            if let Some(old) = self.key {
                monitor.set_key(old, false);
            }
            if let Some(new) = key {
                monitor.set_key(new, true);
            }
        }
        self.key = key;
    }

    fn release_typed(&mut self) {
        for (_, note) in self.typed.drain(..) {
            if let Some(monitor) = &self.monitor {
                monitor.set_key(note, false);
            }
        }
    }

    /// Sets a parameter to the nearest step of `value` and queues the edit if it changed.
    fn set(&self, param: usize, value: f64) {
        let Some(info) = self.panel.params.infos.get(param) else {
            return;
        };
        let steps = info.steps.max(1) as f64;
        let snapped = (value.clamp(0.0, 1.0) * steps).round() / steps;
        if snapped.to_bits() != self.shared.value(param).to_bits() {
            self.shared.set_value(param, snapped);
            self.shared.push(Gesture::Perform(info.id, snapped));
        }
    }

    /// Logical pixels of drag for the full range of the knob at `control`.
    fn drag_range(&self, control: usize) -> f64 {
        let steps = self.panel.controls.get(control).and_then(|c| self.panel.params.infos.get(c.param)).map_or(1, |info| info.steps.max(1));
        (steps as f64 * STEP_PIXELS).min(DRAG_RANGE)
    }

    fn id(&self, param: usize) -> Option<u32> {
        self.panel.params.infos.get(param).map(|info| info.id)
    }

    /// One complete gesture: begin, set, end.
    fn click(&self, param: usize, value: f64) {
        let Some(id) = self.id(param) else {
            return;
        };
        self.shared.push(Gesture::Begin(id));
        self.set(param, value);
        self.shared.push(Gesture::End(id));
    }

    /// Loads the factory patch `step` places from the one shown: one complete edit for
    /// every parameter that differs, so the host records each, inside one group, so a
    /// host that honors groups undoes the patch change as one step.
    fn step_patch(&self, step: i32) {
        let count = self.panel.params.patches.len();
        if count == 0 {
            return;
        }
        let value = |param: usize| self.shared.value(param);
        let shown = self.panel.current_patch(self.shared.patch(), &value);
        let next = (shown as i64 + step as i64).rem_euclid(count as i64) as usize;
        self.shared.set_patch(next);
        let mut grouped = false;
        for (param, want) in &self.panel.params.patches[next].values {
            let steps = self.panel.params.infos.get(*param).map_or(1, |info| info.steps.max(1)) as f64;
            if (self.shared.value(*param) * steps).round() != (want * steps).round() {
                if !grouped {
                    self.shared.push(Gesture::GroupBegin);
                    grouped = true;
                }
                self.click(*param, *want);
            }
        }
        if grouped {
            self.shared.push(Gesture::GroupEnd);
        }
    }

    fn end_drag(&mut self) {
        self.set_key(None);
        if let Some(drag) = self.drag.take() {
            if let Some(id) = self.panel.controls.get(drag.control).and_then(|c| self.id(c.param)) {
                self.shared.push(Gesture::End(id));
            }
        }
    }

    fn press(&mut self, now_ms: u64) {
        self.end_drag();
        let Some(index) = self.hit() else {
            self.last_press = None;
            let key = self.logical().and_then(|(x, y)| self.panel.key_at(x, y));
            self.set_key(key);
            return;
        };
        let control = self.panel.controls[index];
        if let Kind::Patch(step) = control.kind {
            self.last_press = None;
            self.step_patch(step);
            return;
        }
        let Some(info) = self.panel.params.infos.get(control.param).copied() else {
            return;
        };
        let current = self.shared.value(control.param);
        match control.kind {
            Kind::Radio(plain) => self.click(control.param, plain as f64 / info.steps.max(1) as f64),
            Kind::Toggle => self.click(control.param, if current >= 0.5 { 0.0 } else { 1.0 }),
            Kind::Patch(_) => {}
            Kind::Knob => {
                let double = self.last_press.is_some_and(|(at, last)| last == index && now_ms.saturating_sub(at) <= DOUBLE_CLICK_MS);
                if double {
                    self.last_press = None;
                    self.click(control.param, info.default);
                } else {
                    self.last_press = Some((now_ms, index));
                    self.shared.push(Gesture::Begin(info.id));
                    self.drag = Some(Drag { control: index, value: current });
                }
            }
        }
    }
}

impl Drop for Ui {
    /// No key stays down and no gesture stays open after the editor is gone.
    fn drop(&mut self) {
        if let Some(drag) = self.drag.take() {
            if let Some(id) = self.panel.controls.get(drag.control).and_then(|c| self.id(c.param)) {
                self.shared.push(Gesture::End(id));
            }
        }
        if let Some(monitor) = &self.monitor {
            monitor.clear_keys();
        }
    }
}
