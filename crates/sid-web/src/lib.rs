//! The web page's two halves, in one wasm module that the page instantiates twice.
//!
//! On the main thread (`ui_*`): the editor. The page feeds it pointer and key events,
//! copies its picture to a canvas, and reads the parameter values and held keys to send
//! to the audio thread.
//!
//! On the audio thread (`synth_*`): the instrument. The worklet writes the values and
//! keys it was sent, pulls samples, and sends some of them back with the envelope levels
//! for the editor's monitor.
//!
//! The two instances share no memory (that needs cross-origin isolation, which GitHub
//! Pages cannot set up), so everything between them is copied by the page's JavaScript.
//! Each instance is single-threaded, which is what makes the `static mut` state sound.
//!
//! Nothing here is used by the plugin. Never let this ABI drift from docs/editor.js and
//! docs/editor-worklet.js: they are its only callers.
#![allow(static_mut_refs)]

use std::str::FromStr;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::Arc;

use sid_editor::monitor::Monitor;
use sid_editor::ui::{Code, Ui};
use sid_editor::Shared;
use sid_params::params;
use sid_params::player::Player;

// ---------------------------------------------------------------- main thread: the editor

/// Samples the page may hand over in one [ui_monitor] call.
const MONITOR_CAPACITY: usize = 4096;
/// Bytes of key code text the page may write at [ui_text].
const TEXT_CAPACITY: usize = 32;

struct Editor {
    ui: Ui,
    shared: Arc<Shared>,
    monitor: Arc<Monitor>,
    width: usize,
    height: usize,
    /// The picture as the editor draws it, `0x00RRGGBB`.
    frame: Vec<u32>,
    /// The picture as a canvas takes it: red, green, blue, alpha bytes.
    rgba: Vec<u8>,
    values: Vec<f64>,
    keys: [u32; 4],
    samples: Vec<f32>,
    text: [u8; TEXT_CAPACITY],
}

static mut EDITOR: Option<Editor> = None;

fn editor() -> Option<&'static mut Editor> {
    // SAFETY: one thread per instance, and no export calls another while holding this.
    unsafe { EDITOR.as_mut() }
}

/// Creates the editor for a canvas of `width` by `height` device pixels.
#[no_mangle]
pub extern "C" fn ui_init(width: u32, height: u32) {
    let values: Arc<[AtomicU64]> =
        (0..params::COUNT).map(|index| AtomicU64::new(params::def(index).map_or(0.0, |d| d.default_normalized()).to_bits())).collect();
    let shared = Shared::new(values, Arc::new(AtomicUsize::new(0)));
    let monitor = Monitor::new();
    let ui = Ui::new(shared.clone(), sid_params::editing::editor_params(), Some(monitor.clone()), width, height);
    let mut editor = Editor {
        ui,
        shared,
        monitor,
        width: 0,
        height: 0,
        frame: Vec::new(),
        rgba: Vec::new(),
        values: vec![0.0; params::COUNT],
        keys: [0; 4],
        samples: vec![0.0; MONITOR_CAPACITY],
        text: [0; TEXT_CAPACITY],
    };
    editor.size(width, height);
    // SAFETY: as in `editor`.
    unsafe { EDITOR = Some(editor) };
}

impl Editor {
    fn size(&mut self, width: u32, height: u32) {
        let (width, height) = (width.clamp(1, 8192), height.clamp(1, 8192));
        self.width = width as usize;
        self.height = height as usize;
        self.frame = vec![0; self.width * self.height];
        self.rgba = vec![0; self.width * self.height * 4];
        self.ui.resize(width, height);
    }
}

#[no_mangle]
pub extern "C" fn ui_resize(width: u32, height: u32) {
    if let Some(editor) = editor() {
        editor.size(width, height);
    }
}

/// Takes the newest monitor picture and redraws if anything changed, or if `force` is
/// not 0. Returns 1 when [ui_pixels] holds a new picture.
#[no_mangle]
pub extern "C" fn ui_draw(force: i32) -> i32 {
    let Some(editor) = editor() else {
        return 0;
    };
    editor.ui.tick();
    // There is no host here, so nobody wants the gestures: the page reads the values.
    editor.shared.drain_gestures(|_| {});
    if force == 0 && !editor.ui.stale() {
        return 0;
    }
    if !editor.ui.draw(&mut editor.frame) {
        return 0;
    }
    for (bytes, pixel) in editor.rgba.chunks_exact_mut(4).zip(&editor.frame) {
        bytes.copy_from_slice(&[(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8, 255]);
    }
    1
}

/// The picture: width times height times four bytes, valid until the next resize.
#[no_mangle]
pub extern "C" fn ui_pixels() -> *const u8 {
    editor().map_or(std::ptr::null(), |editor| editor.rgba.as_ptr())
}

/// The pointer moved to a position in device pixels of the canvas.
#[no_mangle]
pub extern "C" fn ui_pointer(x: f64, y: f64, shift: i32) {
    if let Some(editor) = editor() {
        editor.ui.pointer_moved(x, y, shift != 0);
    }
}

/// The main button went down or up at the last pointer position; `now_ms` times
/// double-clicks.
#[no_mangle]
pub extern "C" fn ui_button(down: i32, now_ms: f64) {
    if let Some(editor) = editor() {
        editor.ui.button(down != 0, now_ms.max(0.0) as u64);
    }
}

#[no_mangle]
pub extern "C" fn ui_leave() {
    if let Some(editor) = editor() {
        editor.ui.pointer_left();
    }
}

/// The canvas lost keyboard focus, or the page was hidden.
#[no_mangle]
pub extern "C" fn ui_blur() {
    if let Some(editor) = editor() {
        editor.ui.closing();
    }
}

/// Where the page writes a key's `KeyboardEvent.code` before calling [ui_key].
#[no_mangle]
pub extern "C" fn ui_text() -> *mut u8 {
    editor().map_or(std::ptr::null_mut(), |editor| editor.text.as_mut_ptr())
}

/// A key went down or up; its code is the first `length` bytes at [ui_text]. Returns 1 if
/// the editor used the key, so the page can keep it from scrolling or typing.
#[no_mangle]
pub extern "C" fn ui_key(length: u32, down: i32, repeat: i32, plain: i32) -> i32 {
    let Some(editor) = editor() else {
        return 0;
    };
    let Some(code) = editor.text.get(..length as usize).and_then(|bytes| std::str::from_utf8(bytes).ok()).and_then(|name| Code::from_str(name).ok()) else {
        return 0;
    };
    editor.ui.key(code, down != 0, repeat != 0, plain != 0) as i32
}

#[no_mangle]
pub extern "C" fn ui_value_count() -> u32 {
    params::COUNT as u32
}

/// The normalized parameter values, by index, as of this call.
#[no_mangle]
pub extern "C" fn ui_values() -> *const f64 {
    let Some(editor) = editor() else {
        return std::ptr::null();
    };
    for (index, value) in editor.values.iter_mut().enumerate() {
        *value = editor.shared.value(index);
    }
    editor.values.as_ptr()
}

/// The keys held on the on-screen and computer keyboards as of this call: four 32-bit
/// words, one bit per note, lowest note first.
#[no_mangle]
pub extern "C" fn ui_keys() -> *const u32 {
    let Some(editor) = editor() else {
        return std::ptr::null();
    };
    let [low, high] = editor.monitor.keys();
    editor.keys = [low as u32, (low >> 32) as u32, high as u32, (high >> 32) as u32];
    editor.keys.as_ptr()
}

/// The audio thread's sample rate, so the scope shows the same time span at any rate.
#[no_mangle]
pub extern "C" fn ui_rate(rate: f64) {
    if let Some(editor) = editor() {
        editor.monitor.set_sample_rate(rate.clamp(8000.0, 768_000.0) as u32);
    }
}

/// Where the page writes samples from the audio thread before calling [ui_monitor].
#[no_mangle]
pub extern "C" fn ui_samples() -> *mut f32 {
    editor().map_or(std::ptr::null_mut(), |editor| editor.samples.as_mut_ptr())
}

#[no_mangle]
pub extern "C" fn ui_sample_capacity() -> u32 {
    MONITOR_CAPACITY as u32
}

/// Display data from the audio thread: `count` samples at [ui_samples], and the
/// envelope level and held note of each voice after them, packed as [synth_envelopes]
/// and [synth_notes] return them.
#[no_mangle]
pub extern "C" fn ui_monitor(count: u32, envelopes: u32, notes: u32) {
    if let Some(editor) = editor() {
        let count = (count as usize).min(MONITOR_CAPACITY);
        let unpack = |word: u32| [word as u8, (word >> 8) as u8, (word >> 16) as u8];
        editor.monitor.push(&editor.samples[..count], unpack(envelopes), unpack(notes));
    }
}

// --------------------------------------------------------- audio thread: the instrument

/// Samples one [synth_render] call may ask for. A worklet block is 128.
const RENDER_CAPACITY: usize = 4096;

struct Synth {
    player: Player,
    values: Vec<f64>,
    out: Vec<f32>,
}

static mut SYNTH: Option<Synth> = None;

fn synth() -> Option<&'static mut Synth> {
    // SAFETY: as in `editor`.
    unsafe { SYNTH.as_mut() }
}

/// Builds the instrument. Allocates: call it when the worklet is set up, never from its
/// `process`.
#[no_mangle]
pub extern "C" fn synth_init(rate: f64) {
    let synth = Synth {
        player: Player::new(rate.clamp(8000.0, 768_000.0).round() as u32),
        values: (0..params::COUNT).map(|index| params::def(index).map_or(0.0, |d| d.default_normalized())).collect(),
        out: vec![0.0; RENDER_CAPACITY],
    };
    // SAFETY: as in `editor`.
    unsafe { SYNTH = Some(synth) };
}

/// Where the worklet writes the normalized parameter values before [synth_apply]:
/// [ui_value_count] of them.
#[no_mangle]
pub extern "C" fn synth_values() -> *mut f64 {
    synth().map_or(std::ptr::null_mut(), |synth| synth.values.as_mut_ptr())
}

/// Takes the values at [synth_values] and the held keys, as [ui_keys] gives them. They
/// sound from the next [synth_render]. No allocation.
#[no_mangle]
pub extern "C" fn synth_apply(keys0: u32, keys1: u32, keys2: u32, keys3: u32) {
    let Some(synth) = synth() else {
        return;
    };
    for (index, value) in synth.values.iter().enumerate() {
        synth.player.set_value(index, *value);
    }
    synth.player.set_keys([keys0 as u64 | (keys1 as u64) << 32, keys2 as u64 | (keys3 as u64) << 32]);
}

/// Renders the next `count` mono samples and returns where they are. No allocation.
#[no_mangle]
pub extern "C" fn synth_render(count: u32) -> *const f32 {
    let Some(synth) = synth() else {
        return std::ptr::null();
    };
    let count = (count as usize).min(RENDER_CAPACITY);
    synth.player.render(&mut synth.out[..count]);
    synth.out.as_ptr()
}

fn pack(bytes: [u8; 3]) -> u32 {
    bytes[0] as u32 | (bytes[1] as u32) << 8 | (bytes[2] as u32) << 16
}

/// The envelope level of each voice, one byte each, lowest byte voice 1.
#[no_mangle]
pub extern "C" fn synth_envelopes() -> u32 {
    synth().map_or(0, |synth| pack(synth.player.envelopes()))
}

/// The note each voice holds, one byte each, 255 for none.
#[no_mangle]
pub extern "C" fn synth_notes() -> u32 {
    synth().map_or(0x00FF_FFFF, |synth| pack(synth.player.notes()))
}
