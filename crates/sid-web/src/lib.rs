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
//! Nothing here is used by the plugin. Never let this ABI drift from docs/player.js and
//! docs/player-worklet.js: they are its only callers.
#![allow(static_mut_refs)]

use std::str::FromStr;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::Arc;

use sid_editor::monitor::{Chip, Monitor, CHIPS, REGISTERS};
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
    /// What [ui_chips] takes: see [CHIP_MESSAGE].
    chips: [u8; CHIP_MESSAGE],
    /// What [ui_preview] took of a playing tune, for the page to send to the audio thread.
    preview: Vec<f32>,
    text: [u8; TEXT_CAPACITY],
    /// A dropped file's bytes, sized by [ui_file].
    file: Vec<u8>,
    /// What [ui_program] returns.
    program: [u8; PROGRAM_MESSAGE],
}

/// A register program between the two threads: a byte that says whether there is one,
/// then its bytes (`sid_params::program`).
const PROGRAM_MESSAGE: usize = 1 + sid_params::program::BYTES;

/// Four chips between the two threads: each its registers, then its envelope levels.
const CHIP_BYTES: usize = REGISTERS + 3;
/// And after the chips the grains that sound, for the grains page's picture: the words of
/// `sid_params::grains::Source::view`, eight bytes each.
const CHIP_PART: usize = CHIPS * CHIP_BYTES;
const CHIP_MESSAGE: usize = CHIP_PART + 8 * sid_editor::monitor::GRAIN_WORDS;

/// How many bytes [ui_program] returns and [synth_program] takes. The same in both
/// instances; the page asks instead of knowing.
#[no_mangle]
pub extern "C" fn program_message_length() -> u32 {
    PROGRAM_MESSAGE as u32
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
        sid_params::patches::start_plain().iter().enumerate().map(|(index, plain)| AtomicU64::new(params::def(index).map_or(0.0, |d| d.to_normalized(*plain)).to_bits())).collect();
    let shared = Shared::new(values, Arc::new(AtomicUsize::new(sid_params::patches::start())), Arc::default());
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
        chips: [0; CHIP_MESSAGE],
        preview: Vec::new(),
        text: [0; TEXT_CAPACITY],
        file: Vec::new(),
        program: [0; PROGRAM_MESSAGE],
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
/// not 0. `now_ms` is the clock of [ui_button]. Returns 1 when [ui_pixels] holds a new picture.
#[no_mangle]
pub extern "C" fn ui_draw(force: i32, now_ms: f64) -> i32 {
    let Some(editor) = editor() else {
        return 0;
    };
    editor.ui.tick_at(now_ms.max(0.0) as u64);
    // There is no host here, so nobody wants the gestures: the page reads the values.
    editor.shared.drain_gestures(|gesture| {
        if let sid_editor::Gesture::Capture = gesture {
            CAPTURES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    });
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

/// The page's build, for the back of the panel: the first `length` bytes at [ui_text].
#[no_mangle]
pub extern "C" fn ui_build(length: u32) {
    let Some(editor) = editor() else {
        return;
    };
    if let Some(build) = editor.text.get(..length as usize).and_then(|bytes| std::str::from_utf8(bytes).ok()) {
        editor.ui.set_page_build(build);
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

/// Makes room for a dropped file of `length` bytes and returns where the page writes
/// them, or null if that is larger than any tune.
#[no_mangle]
pub extern "C" fn ui_file(length: u32) -> *mut u8 {
    let Some(editor) = editor() else {
        return std::ptr::null_mut();
    };
    if length as u64 > sid_editor::ui::MAX_TUNE_BYTES {
        return std::ptr::null_mut();
    }
    editor.file.clear();
    editor.file.resize(length as usize, 0);
    editor.file.as_mut_ptr()
}

/// A file was dropped on the canvas: its bytes are at [ui_file], and the first
/// `name_length` bytes at [ui_text] are its name. A tune is read a slice at a time by the
/// [ui_draw] calls that follow, with its progress in the footer; then its instruments
/// are in the patch selector and the first is loaded. Anything else leaves a message.
#[no_mangle]
pub extern "C" fn ui_drop(name_length: u32) -> i32 {
    let Some(editor) = editor() else {
        return 0;
    };
    let name = editor.text.get(..name_length as usize).map(|bytes| String::from_utf8_lossy(bytes).into_owned()).unwrap_or_default();
    let taken = editor.ui.drop_tune(&name, &editor.file);
    editor.file = Vec::new();
    taken as i32
}

/// The subsong the patch selector's instruments are from, 0 the first: the one the page
/// hands to [export_begin]. The panel's stepper changes it.
#[no_mangle]
pub extern "C" fn ui_song() -> u32 {
    editor().map_or(0, |editor| editor.ui.song())
}

/// Takes a dropped tune's instruments out of the patch selector again, and its program:
/// what the page's button does when it also empties its storage. Returns 1 if there was
/// anything to take out.
#[no_mangle]
pub extern "C" fn ui_forget() -> i32 {
    editor().is_some_and(|editor| editor.ui.forget_tune()) as i32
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

/// How often the panel has asked for the grains' note to be captured again (RECAPTURE, a
/// patch chosen with grains on).
static CAPTURES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// That count, for the page to pass to [synth_captures] with the values.
#[no_mangle]
pub extern "C" fn ui_captures() -> u32 {
    CAPTURES.load(std::sync::atomic::Ordering::Relaxed)
}

/// [ui_captures] as the page last read it, before [synth_apply]: when it has moved and
/// grains are on, that call captures the note again.
#[no_mangle]
pub extern "C" fn synth_captures(count: u32) {
    if let Some(synth) = synth() {
        synth.captures = count;
    }
}

/// The register program the panel's switch has on, for the page to copy to
/// [synth_program]: [program_message_length] bytes, the first 0 if there is none.
#[no_mangle]
pub extern "C" fn ui_program() -> *const u8 {
    let Some(editor) = editor() else {
        return std::ptr::null();
    };
    editor.program = [0; PROGRAM_MESSAGE];
    if let Some(bytes) = editor.shared.program().in_use() {
        editor.program[0] = 1;
        editor.program[1..].copy_from_slice(&bytes);
    }
    editor.program.as_ptr()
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

/// Display data from the audio thread: `count` samples at [ui_samples], and after them
/// the envelope level of each voice row, packed as [synth_envelopes] returns it, and the
/// held notes, as the three words of [synth_notes].
#[no_mangle]
pub extern "C" fn ui_monitor(count: u32, envelopes: u32, notes0: u32, notes1: u32, notes2: u32) {
    if let Some(editor) = editor() {
        let count = (count as usize).min(MONITOR_CAPACITY);
        let words = [notes0, notes1, notes2];
        let notes = std::array::from_fn(|voice| (words[voice / 4] >> (8 * (voice % 4))) as u8);
        editor.monitor.push(&editor.samples[..count], [envelopes as u8, (envelopes >> 8) as u8, (envelopes >> 16) as u8], notes);
    }
}

/// How many bytes [synth_chips] gives and [ui_chips] takes.
#[no_mangle]
pub extern "C" fn chip_message_length() -> u32 {
    CHIP_MESSAGE as u32
}

/// Where the page writes what [synth_chips] gave, before it calls [ui_chips_written].
#[no_mangle]
pub extern "C" fn ui_chips() -> *mut u8 {
    editor().map_or(std::ptr::null_mut(), |editor| editor.chips.as_mut_ptr())
}

#[no_mangle]
pub extern "C" fn ui_chips_written() {
    if let Some(editor) = editor() {
        let bytes = &editor.chips;
        editor.monitor.push_chips(&std::array::from_fn(|chip| {
            let at = |offset: usize| bytes[chip * CHIP_BYTES + offset];
            Chip { registers: std::array::from_fn(at), envelopes: std::array::from_fn(|voice| at(REGISTERS + voice)) }
        }));
        editor.monitor.push_grains(&std::array::from_fn(|word| u64::from_le_bytes(std::array::from_fn(|byte| bytes[CHIP_PART + word * 8 + byte]))));
    }
}

/// A tune the panel's PLAY button plays is rendered here, on the main thread, and the
/// page carries it to the audio thread: takes up to `max` of its samples that are due and
/// returns how many, which are then at [ui_preview_data]. The page asks for as many as
/// the audio clock has moved on.
#[no_mangle]
pub extern "C" fn ui_preview(max: u32) -> u32 {
    let Some(editor) = editor() else {
        return 0;
    };
    editor.preview.resize((max as usize).min(sid_editor::monitor::PREVIEW_RING), 0.0);
    let count = editor.monitor.preview_take(&mut editor.preview);
    count as u32
}

/// How many of the samples [ui_preview] gave are not played yet: the back of the panel
/// shows the tune's chip as it is heard.
#[no_mangle]
pub extern "C" fn ui_preview_held(samples: u32) {
    if let Some(editor) = editor() {
        editor.ui.set_preview_held(samples as usize);
    }
}

#[no_mangle]
pub extern "C" fn ui_preview_data() -> *const f32 {
    editor().map_or(std::ptr::null(), |editor| editor.preview.as_ptr())
}

/// 0 while no tune plays; otherwise a number that changes with every start, so the page
/// can tell a new tune from the one it was carrying.
#[no_mangle]
pub extern "C" fn ui_preview_playing() -> u32 {
    editor().map_or(0, |editor| if editor.monitor.preview_playing() { editor.monitor.preview_starts().max(1) } else { 0 })
}

// ------------------------------------------------------- main thread: exporting a tune
//
// agent_docs/plan-song-export.md. The page keeps the bytes of the tune that was dropped
// and hands them over again here; the package is made in slices between frames, as the
// reading of a dropped tune is, and comes back as the bytes of a ZIP archive that the
// page offers as a download. Nothing leaves the browser.

/// The export's state: one at a time.
#[derive(Default)]
struct Exporting {
    /// The tune's bytes, sized by [export_file].
    file: Vec<u8>,
    job: Option<sid_params::export::Export>,
    /// The finished archive.
    archive: Vec<u8>,
    /// What to tell the user: a summary when it worked, the reason when it did not.
    message: String,
}

static mut EXPORTING: Option<Exporting> = None;

fn exporting() -> &'static mut Exporting {
    // SAFETY: as in `editor`.
    unsafe { EXPORTING.get_or_insert_with(Exporting::default) }
}

/// Makes room for a tune of `length` bytes and returns where the page writes them, or
/// null if that is larger than any tune. Ends an export in progress.
#[no_mangle]
pub extern "C" fn export_file(length: u32) -> *mut u8 {
    let state = exporting();
    *state = Exporting::default();
    if length as u64 > sid_editor::ui::MAX_TUNE_BYTES {
        return std::ptr::null_mut();
    }
    state.file.resize(length as usize, 0);
    state.file.as_mut_ptr()
}

/// Starts exporting the first `seconds` of the tune at [export_file], subsong 0 being the
/// first. Bit 0 of `extras` adds the tune's own sound, bit 1 a REAPER project, bit 2 the
/// tune's sampled sound alone if it plays any (which makes [export_finish] take a
/// second or two), bit 3 an Ableton Live set. Returns 1, or 0 with the reason at [export_message].
#[no_mangle]
pub extern "C" fn export_begin(subsong: u32, seconds: f64, extras: u32) -> i32 {
    let state = exporting();
    let file = std::mem::take(&mut state.file);
    state.archive = Vec::new();
    match sid_params::export::Export::new(&file, subsong, seconds, sid_params::export::Extras::from_bits(extras)) {
        Ok(job) => {
            state.job = Some(job);
            state.message.clear();
            1
        }
        Err(error) => {
            state.job = None;
            state.message = error;
            0
        }
    }
}

/// Does a little more of the export, 10 to 30 ms of work. Returns how far it has come,
/// 0 to 1; at 1 [export_finish] is due. 1 also when no export is running.
#[no_mangle]
pub extern "C" fn export_step() -> f32 {
    exporting().job.as_mut().map_or(1.0, |job| job.step())
}

/// Ends the export. Returns the archive's length in bytes, with the bytes at
/// [export_data] and a summary at [export_message]; or 0 with the reason there.
#[no_mangle]
pub extern "C" fn export_finish() -> u32 {
    let state = exporting();
    let Some(job) = state.job.take() else {
        state.message = "no export is running".to_string();
        return 0;
    };
    let packed = job.finish().and_then(|package| package.zip().map(|archive| (archive, package)).map_err(|error| format!("could not pack the files: {error:?}")));
    match packed {
        Ok((archive, package)) => {
            state.message = format!("{} notes, {} instruments, {:.0} seconds", package.notes, package.patches, package.seconds);
            match package.sample_frames {
                Some(0) => state.message.push_str(", no samples found"),
                Some(frames) => state.message.push_str(&format!(", {:.0} s of samples", frames as f64 / 50.0)),
                None => {}
            }
            state.archive = archive;
            state.archive.len() as u32
        }
        Err(error) => {
            state.message = error;
            0
        }
    }
}

/// The archive [export_finish] made. Valid until the next `export_*` call that changes it.
#[no_mangle]
pub extern "C" fn export_data() -> *const u8 {
    exporting().archive.as_ptr()
}

/// Frees the archive once the page has copied it.
#[no_mangle]
pub extern "C" fn export_clear() {
    let state = exporting();
    state.archive = Vec::new();
    state.file = Vec::new();
    state.job = None;
}

/// The last summary or reason, as ASCII text of [export_message_length] bytes.
#[no_mangle]
pub extern "C" fn export_message() -> *const u8 {
    exporting().message.as_ptr()
}

#[no_mangle]
pub extern "C" fn export_message_length() -> u32 {
    exporting().message.len() as u32
}

// ------------------------------------------------ tables: for a page with controls of its own

/// What [table_patch] gives: a value for each parameter.
static mut TABLE: [f64; params::COUNT] = [0.0; params::COUNT];

/// The index of the parameter with this ID in the values, or -1. For a page that sets
/// values itself, without the panel (`docs/grains.js`).
#[no_mangle]
pub extern "C" fn table_index(id: u32) -> i32 {
    params::index_of(id).map_or(-1, |index| index as i32)
}

/// A parameter's plain value as the normalized one the values hold.
#[no_mangle]
pub extern "C" fn table_normalized(index: u32, plain: i32) -> f64 {
    params::def(index as usize).map_or(0.0, |def| def.to_normalized(plain))
}

/// A parameter's lowest plain value.
#[no_mangle]
pub extern "C" fn table_min(index: u32) -> i32 {
    params::def(index as usize).map_or(0, |def| def.min)
}

/// A parameter's highest plain value.
#[no_mangle]
pub extern "C" fn table_max(index: u32) -> i32 {
    params::def(index as usize).map_or(0, |def| def.max)
}

/// How many factory patches there are.
#[no_mangle]
pub extern "C" fn table_patches() -> u32 {
    sid_params::patches::FACTORY.len() as u32
}

/// A factory patch's name: [table_name_length] bytes of ASCII.
#[no_mangle]
pub extern "C" fn table_name(patch: u32) -> *const u8 {
    sid_params::patches::FACTORY.get(patch as usize).map_or(std::ptr::null(), |patch| patch.name.as_ptr())
}

#[no_mangle]
pub extern "C" fn table_name_length(patch: u32) -> u32 {
    sid_params::patches::FACTORY.get(patch as usize).map_or(0, |patch| patch.name.len() as u32)
}

/// A factory patch as normalized values, [ui_value_count] of them: NaN where the patch
/// sets nothing, as choosing it on the panel leaves that value alone.
#[no_mangle]
pub extern "C" fn table_patch(patch: u32) -> *const f64 {
    // SAFETY: as in `editor`: one thread, and the page reads it before the next call.
    let table = unsafe { &mut *std::ptr::addr_of_mut!(TABLE) };
    table.fill(f64::NAN);
    if let Some(patch) = sid_params::patches::FACTORY.get(patch as usize) {
        for (index, plain) in patch.plain() {
            if let (Some(slot), Some(def)) = (table.get_mut(index), params::def(index)) {
                *slot = def.to_normalized(plain);
            }
        }
    }
    table.as_ptr()
}

// --------------------------------------------------------- audio thread: the instrument

/// Samples one [synth_render] call may ask for. A worklet block is 128.
const RENDER_CAPACITY: usize = 4096;

struct Synth {
    player: Player,
    captures: u32,
    values: Vec<f64>,
    program: [u8; PROGRAM_MESSAGE],
    out: Vec<f32>,
    chips: [u8; CHIP_MESSAGE],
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
        captures: 0,
        player: Player::new(rate.clamp(8000.0, 768_000.0).round() as u32),
        values: sid_params::patches::start_plain().iter().enumerate().map(|(index, plain)| params::def(index).map_or(0.0, |d| d.to_normalized(*plain))).collect(),
        program: [0; PROGRAM_MESSAGE],
        out: vec![0.0; 2 * RENDER_CAPACITY],
        chips: [0; CHIP_MESSAGE],
    };
    let mut synth = synth;
    // No thread to make the grains' note on: where the switch lands, heard once as a gap.
    synth.player.capture_when_switched_on();
    // SAFETY: as in `editor`.
    unsafe { SYNTH = Some(synth) };
}

/// Where the worklet writes the normalized parameter values before [synth_apply]:
/// [ui_value_count] of them.
#[no_mangle]
pub extern "C" fn synth_values() -> *mut f64 {
    synth().map_or(std::ptr::null_mut(), |synth| synth.values.as_mut_ptr())
}

/// Where the worklet writes what [ui_program] gave, before [synth_apply].
#[no_mangle]
pub extern "C" fn synth_program() -> *mut u8 {
    synth().map_or(std::ptr::null_mut(), |synth| synth.program.as_mut_ptr())
}

/// Takes the values at [synth_values], the program at [synth_program] and the held keys,
/// as [ui_keys] gives them. They sound from the next [synth_render]. No allocation.
#[no_mangle]
pub extern "C" fn synth_apply(keys0: u32, keys1: u32, keys2: u32, keys3: u32) {
    let Some(synth) = synth() else {
        return;
    };
    for (index, value) in synth.values.iter().enumerate() {
        synth.player.set_value(index, *value);
    }
    synth.player.set_program(if synth.program[0] != 0 { sid_params::program::decode(&synth.program[1..]) } else { None });
    synth.player.capture_asked(synth.captures);
    synth.player.set_keys([keys0 as u64 | (keys1 as u64) << 32, keys2 as u64 | (keys3 as u64) << 32]);
}

/// Renders the next `count` samples of both channels and returns where the left ones
/// are; the right ones are at [synth_right]. No allocation.
#[no_mangle]
pub extern "C" fn synth_render(count: u32) -> *const f32 {
    let Some(synth) = synth() else {
        return std::ptr::null();
    };
    let count = (count as usize).min(RENDER_CAPACITY);
    let (left, right) = synth.out.split_at_mut(RENDER_CAPACITY);
    synth.player.render_stereo(&mut left[..count], &mut right[..count]);
    synth.out.as_ptr()
}

/// Where the right channel of the last [synth_render] is.
#[no_mangle]
pub extern "C" fn synth_right() -> *const f32 {
    synth().map_or(std::ptr::null(), |synth| synth.out[RENDER_CAPACITY..].as_ptr())
}

fn pack(bytes: [u8; 3]) -> u32 {
    bytes[0] as u32 | (bytes[1] as u32) << 8 | (bytes[2] as u32) << 16
}

/// Each chip's registers and envelope levels now, [chip_message_length] bytes. No
/// allocation.
#[no_mangle]
pub extern "C" fn synth_chips() -> *const u8 {
    let Some(synth) = synth() else {
        return std::ptr::null();
    };
    for (slots, (registers, envelopes)) in synth.chips[..CHIP_PART].chunks_exact_mut(CHIP_BYTES).zip(synth.player.registers()) {
        slots[..REGISTERS].copy_from_slice(&registers);
        slots[REGISTERS..].copy_from_slice(&envelopes);
    }
    for (slots, word) in synth.chips[CHIP_PART..].chunks_exact_mut(8).zip(synth.player.grain_view()) {
        slots.copy_from_slice(&word.to_le_bytes());
    }
    synth.chips.as_ptr()
}

/// The envelope level of each voice, one byte each, lowest byte voice 1.
#[no_mangle]
pub extern "C" fn synth_envelopes() -> u32 {
    synth().map_or(0, |synth| pack(synth.player.envelopes()))
}

/// The notes the voices hold, 255 for none: four voices to a word, lowest byte first,
/// words 0 to 2 for the twelve voices of four chips.
#[no_mangle]
pub extern "C" fn synth_notes(word: u32) -> u32 {
    let Some(synth) = synth() else {
        return u32::MAX;
    };
    let notes = synth.player.notes();
    (0..4).fold(0, |packed, byte| packed | (notes.get(word as usize * 4 + byte).copied().unwrap_or(255) as u32) << (8 * byte))
}
