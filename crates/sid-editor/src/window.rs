//! The window handler: presents the panel and turns pointer events into gestures.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use baseview::{Event, EventStatus, HandlerError, MouseButton, MouseEvent, TimerHandle, WindowContext, WindowEvent, WindowHandler, WindowSize};
use keyboard_types::{Code, KeyState};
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
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Host automation is polled, and redraws capped, at 30 frames a second.
const FRAME: Duration = Duration::from_millis(33);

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

struct Drag {
    control: usize,
    /// The unsnapped position, so slow drags across a stepped parameter still add up.
    value: f64,
}

struct State {
    surface: softbuffer::Surface<WindowContext, WindowContext>,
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
    last_press: Option<(Instant, usize)>,
    /// The monitor picture taken at the last timer tick.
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

pub struct Handler {
    context: WindowContext,
    shared: Arc<Shared>,
    panel: Panel,
    monitor: Option<Arc<Monitor>>,
    wake: Box<dyn Fn() + Send>,
    /// Must be kept: on X11 the timer stops firing once its handle is dropped.
    _timer: TimerHandle,
    state: RefCell<State>,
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

impl Handler {
    pub fn new(context: WindowContext, shared: Arc<Shared>, params: EditorParams, monitor: Option<Arc<Monitor>>, wake: Box<dyn Fn() + Send>) -> Result<Handler, HandlerError> {
        let display = softbuffer::Context::new(context.clone())?;
        let mut surface = softbuffer::Surface::new(&display, context.clone())?;
        let size = context.size().physical;
        surface.resize(size.width.try_into()?, size.height.try_into()?)?;
        // Stops with the window; nothing runs while the editor is closed.
        let timer = context.create_timer(FRAME)?;
        let state = State {
            surface,
            width: size.width,
            height: size.height,
            backdrop: Vec::new(),
            scratch: Vec::new(),
            pointer: (0.0, 0.0),
            hover: None,
            drag: None,
            last_press: None,
            frame: None,
            button_down: false,
            key: None,
            typed: Vec::with_capacity(16),
            base: BASE_NOTE,
            drawn: None,
        };
        Ok(Handler { context, shared, panel: Panel::new(params), monitor, wake, _timer: timer, state: RefCell::new(state) })
    }

    /// Everything a frame depends on, folded into one number.
    fn digest(&self, state: &State) -> u64 {
        let mut digest = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |word: u64| digest = (digest ^ word).wrapping_mul(0x0000_0100_0000_01b3);
        for index in 0..self.panel.params.infos.len() {
            mix(self.shared.value(index).to_bits());
        }
        mix(state.drag.as_ref().map(|d| d.control).or(state.hover).map_or(u64::MAX, |i| i as u64));
        mix(state.key.map_or(u64::MAX, u64::from));
        mix(self.shared.patch() as u64);
        mix(state.base as u64);
        if let Some(frame) = &state.frame {
            for (low, high) in frame.scope {
                mix((low as u8 as u64) << 8 | high as u8 as u64);
            }
            mix(u32::from_le_bytes([frame.envelopes[0], frame.envelopes[1], frame.envelopes[2], 0]) as u64);
            mix(u32::from_le_bytes([frame.notes[0], frame.notes[1], frame.notes[2], 0]) as u64);
        }
        digest
    }

    fn hit(&self, state: &State) -> Option<usize> {
        let (x, y) = self.logical(state)?;
        self.panel.hit(x, y)
    }

    /// Presses `key` on the on-screen keyboard and releases the one held before.
    fn set_key(&self, state: &mut State, key: Option<u8>) {
        if state.key == key {
            return;
        }
        if let Some(monitor) = &self.monitor {
            if let Some(old) = state.key {
                monitor.set_key(old, false);
            }
            if let Some(new) = key {
                monitor.set_key(new, true);
            }
        }
        state.key = key;
    }

    fn release_typed(&self, state: &mut State) {
        for (_, note) in state.typed.drain(..) {
            if let Some(monitor) = &self.monitor {
                monitor.set_key(note, false);
            }
        }
    }

    /// A computer key went down or up. Returns whether the editor used it; anything else
    /// goes back to the host, so its shortcuts keep working.
    fn typed(&self, state: &mut State, code: Code, down: bool, repeat: bool, plain: bool) -> bool {
        if let Some((_, semitone)) = NOTE_KEYS.iter().find(|(key, _)| *key == code) {
            if !down {
                // Always release, whatever modifier is held by now.
                let Some(at) = state.typed.iter().position(|(held, _)| held == semitone) else {
                    return false;
                };
                let (_, note) = state.typed.swap_remove(at);
                if let Some(monitor) = &self.monitor {
                    // Unless the pointer holds the same key on the strip.
                    if state.key != Some(note) {
                        monitor.set_key(note, false);
                    }
                }
                return true;
            }
            if !plain {
                return false;
            }
            let note = state.base + semitone;
            if !repeat && note <= 127 && !state.typed.iter().any(|(held, _)| held == semitone) && state.typed.len() < state.typed.capacity() {
                state.typed.push((*semitone, note));
                if let Some(monitor) = &self.monitor {
                    monitor.set_key(note, true);
                }
            }
            return true;
        }
        if plain && matches!(code, Code::Minus | Code::Equal) {
            if down {
                state.base = if code == Code::Minus { state.base.saturating_sub(12) } else { (state.base + 12).min(HIGHEST_BASE) };
            }
            return true;
        }
        false
    }

    /// The pointer position in the panel's logical pixels, if it is over the panel.
    fn logical(&self, state: &State) -> Option<(i32, i32)> {
        let scale = scale(state.width, state.height);
        let (pw, ph, left, top) = placement(state.width, state.height);
        let (x, y) = (state.pointer.0 as i32 - left as i32, state.pointer.1 as i32 - top as i32);
        if x < 0 || y < 0 || x >= pw as i32 || y >= ph as i32 {
            return None;
        }
        Some((scale.logical(x), scale.logical(y)))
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
    /// every parameter that differs, so the host records and can undo each.
    fn step_patch(&self, step: i32) {
        let count = self.panel.params.patches.len();
        if count == 0 {
            return;
        }
        let value = |param: usize| self.shared.value(param);
        let shown = self.panel.current_patch(self.shared.patch(), &value);
        let next = (shown as i64 + step as i64).rem_euclid(count as i64) as usize;
        self.shared.set_patch(next);
        for (param, want) in &self.panel.params.patches[next].values {
            let steps = self.panel.params.infos.get(*param).map_or(1, |info| info.steps.max(1)) as f64;
            if (self.shared.value(*param) * steps).round() != (want * steps).round() {
                self.click(*param, *want);
            }
        }
    }

    fn end_drag(&self, state: &mut State) {
        self.set_key(state, None);
        if let Some(drag) = state.drag.take() {
            if let Some(id) = self.panel.controls.get(drag.control).and_then(|c| self.id(c.param)) {
                self.shared.push(Gesture::End(id));
            }
        }
    }

    fn press(&self, state: &mut State) {
        self.end_drag(state);
        let Some(index) = self.hit(state) else {
            state.last_press = None;
            let key = self.logical(state).and_then(|(x, y)| self.panel.key_at(x, y));
            self.set_key(state, key);
            return;
        };
        let control = self.panel.controls[index];
        if let Kind::Patch(step) = control.kind {
            state.last_press = None;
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
                let now = Instant::now();
                let double = state.last_press.is_some_and(|(at, last)| last == index && now.duration_since(at) <= DOUBLE_CLICK);
                if double {
                    state.last_press = None;
                    self.click(control.param, info.default);
                } else {
                    state.last_press = Some((now, index));
                    self.shared.push(Gesture::Begin(info.id));
                    state.drag = Some(Drag { control: index, value: current });
                }
            }
        }
    }
}

impl Drop for Handler {
    /// No key stays down and no gesture stays open after the window is gone.
    fn drop(&mut self) {
        if let Some(drag) = self.state.get_mut().drag.take() {
            if let Some(id) = self.panel.controls.get(drag.control).and_then(|c| self.id(c.param)) {
                self.shared.push(Gesture::End(id));
            }
        }
        if let Some(monitor) = &self.monitor {
            monitor.clear_keys();
        }
    }
}

impl WindowHandler for Handler {
    fn draw(&self) -> Result<(), HandlerError> {
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        let (width, height) = (state.width as usize, state.height as usize);
        let scale = scale(state.width, state.height);
        state.drawn = Some(self.digest(state));

        // The panel is drawn at its own size and placed in the middle of the window.
        let (pw, ph, left, top) = placement(state.width, state.height);
        if state.backdrop.len() != pw * ph {
            state.backdrop = vec![0; pw * ph];
            state.scratch = vec![0; pw * ph];
            self.panel.draw_static(&mut Canvas::new(&mut state.backdrop, pw, ph, scale));
        }
        state.scratch.copy_from_slice(&state.backdrop);
        let active = state.drag.as_ref().map(|d| d.control).or(state.hover);
        let value = |param: usize| self.shared.value(param);
        let patch = self.panel.current_patch(self.shared.patch(), &value);
        self.panel.draw_dynamic(&mut Canvas::new(&mut state.scratch, pw, ph, scale), &value, active, state.frame.as_ref(), state.key, patch, Some(state.base));

        let mut buffer = state.surface.buffer_mut()?;
        if buffer.len() < width * height {
            return Ok(());
        }
        buffer.fill(BG);
        for (row, line) in state.scratch.chunks_exact(pw).enumerate() {
            let at = (top + row) * width + left;
            buffer[at..at + pw].copy_from_slice(line);
        }
        // A window of its own can get a 32-bit visual on X11, where the top byte is alpha
        // and zero means transparent. A 24-bit visual ignores the byte.
        #[cfg(target_os = "linux")]
        for pixel in buffer.iter_mut() {
            *pixel |= 0xFF00_0000;
        }
        buffer.present()?;
        Ok(())
    }

    fn resized(&self, new_size: WindowSize) -> Result<(), HandlerError> {
        let mut state = self.state.borrow_mut();
        if let (Some(width), Some(height)) = (NonZeroU32::new(new_size.physical.width), NonZeroU32::new(new_size.physical.height)) {
            state.surface.resize(width, height)?;
            state.width = width.get();
            state.height = height.get();
            state.backdrop = Vec::new();
        }
        Ok(())
    }

    fn on_timer(&self, _timer: &TimerHandle) {
        // Redraw when what is on screen is stale: host automation, our own edits, or a
        // monitor picture that differs from the one shown. Silence costs no redraws.
        let mut state = self.state.borrow_mut();
        state.frame = self.monitor.as_ref().map(|monitor| monitor.frame(SCOPE_HALF));
        if state.drawn != Some(self.digest(&state)) {
            self.context.request_redraw();
        }
    }

    fn on_event(&self, event: Event) -> EventStatus {
        // Take the keyboard, so the computer keys play after a click on the panel. Done
        // before the state is borrowed: where taking focus delivers the focus events at
        // once (Windows), they arrive in this same handler.
        if matches!(event, Event::Mouse(MouseEvent::ButtonPressed { button: MouseButton::Left, .. })) && !self.context.has_focus() {
            let _ = self.context.focus();
        }
        let stale = {
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        match event {
            Event::Mouse(MouseEvent::CursorMoved { position, modifiers }) => {
                let previous = state.pointer;
                state.pointer = (position.x, position.y);
                let range = state.drag.as_ref().map_or(DRAG_RANGE, |drag| self.drag_range(drag.control));
                let dragged = match state.drag.as_mut() {
                    Some(drag) => {
                        let moved = (previous.1 - position.y) / factor(state.width, state.height) / range;
                        drag.value = (drag.value + if modifiers.shift() { moved * FINE } else { moved }).clamp(0.0, 1.0);
                        Some((drag.control, drag.value))
                    }
                    None => None,
                };
                match dragged {
                    Some((control, value)) => self.set(self.panel.controls[control].param, value),
                    None => {
                        state.hover = self.hit(state);
                        // Sliding along the keyboard with the button down plays each key.
                        if state.key.is_some() {
                            if let Some(key) = self.logical(state).and_then(|(x, y)| self.panel.key_at(x, y)) {
                                self.set_key(state, Some(key));
                            }
                        }
                    }
                }
            }
            Event::Mouse(MouseEvent::ButtonPressed { button: MouseButton::Left, .. }) => {
                state.button_down = true;
                self.press(state)
            }
            Event::Keyboard(key) => {
                let modifiers = key.modifiers;
                let plain = !(modifiers.ctrl() || modifiers.alt() || modifiers.meta());
                if !self.typed(state, key.code, key.state == KeyState::Down, key.repeat, plain) {
                    return EventStatus::Ignored;
                }
            }
            Event::Mouse(MouseEvent::ButtonReleased { button: MouseButton::Left, .. }) => {
                state.button_down = false;
                self.end_drag(state)
            }
            Event::Mouse(MouseEvent::CursorLeft) => state.hover = None,
            // A gesture never outlives the window's focus or the window.
            // The window is going: nothing outlives it.
            Event::Window(WindowEvent::WillClose) => {
                state.button_down = false;
                self.end_drag(state);
                self.release_typed(state);
            }
            // Keyboard focus went elsewhere. Typed notes end, since their key-up would
            // never arrive. A drag or a held key of the strip goes on while the button is
            // down: inside a host, the click that starts a drag also makes the host move
            // focus, and ending the drag on that made knobs fail to grab. The release
            // ends it, and the pointer stays ours until then.
            Event::Window(WindowEvent::Unfocused) => {
                if !state.button_down {
                    self.end_drag(state);
                }
                self.release_typed(state);
            }
            Event::Mouse(_) => {}
            // Keys go back to the host, so DAW shortcuts and the keyboard piano keep working.
            _ => return EventStatus::Ignored,
        }
        state.drawn != Some(self.digest(state))
        };
        // Gestures may have been queued; the plugin decides when to deliver them. Called
        // with the state released: on Windows and macOS this calls the host, which may
        // send events back before it returns.
        (self.wake)();
        if stale {
            self.context.request_redraw();
        }
        EventStatus::Captured
    }
}
