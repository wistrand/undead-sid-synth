//! The UndeadSID editor.
//!
//! The panel (layout, drawing, hit testing) is in `panel.rs` and what input does to it in
//! `ui.rs`. Neither needs a window, so they also build for a web page. The window itself
//! (`window.rs`, [Editor], [run_standalone]) is behind the default feature `window`.
//!
//! This crate knows nothing about VST3. The plugin gives it the host's window, a shared
//! table of normalized parameter values and a wake-up callback; it gives back gestures.
//!
//! Threads: on Linux baseview runs the window on its own thread, on Windows and macOS on
//! the host's main thread. So everything shared with the plugin is atomic or behind a
//! mutex, and gestures are queued, not delivered: the plugin drains them on the host's
//! main thread, where the host expects to be told about edits. Nothing here is ever
//! touched by the audio thread.

pub mod monitor;
pub mod panel;
pub mod ui;
#[cfg(feature = "window")]
mod window;
#[cfg(feature = "window")]
mod open;

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(feature = "window")]
pub use open::{run_standalone, Editor, Parent};

/// The panel size in logical pixels. The plan's 3:2 panel plus the modulation row and
/// the keyboard strip.
pub const WIDTH: u32 = 480;
pub const HEIGHT: u32 = 422;
/// The largest window, as a multiple of the panel size.
pub const MAX_SCALE: u32 = 4;

/// The smallest window, as a fraction of the panel size (one half). The same as the
/// smallest scale `sid_draw::Scale` draws at: below it the panel would be cropped.
const MIN_DIVISOR: u32 = 2;

/// The nearest size the window may have to the one asked for. Any shape is accepted, so
/// the host never has to scroll: the panel is scaled to fit and centered.
pub fn constrain_size(width: i32, height: i32) -> (u32, u32) {
    ((width.max(0) as u32).clamp(WIDTH / MIN_DIVISOR, WIDTH * MAX_SCALE), (height.max(0) as u32).clamp(HEIGHT / MIN_DIVISOR, HEIGHT * MAX_SCALE))
}

/// What the user did to a parameter. `Begin` and `End` bracket one drag, so the host can
/// record it as one automation gesture and one undo step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    Begin(u32),
    Perform(u32, f64),
    End(u32),
    /// The edits up to the next [Gesture::GroupEnd] are one action of the user's (a
    /// patch change), for the host to undo as one. Each is still a complete edit.
    GroupBegin,
    GroupEnd,
    /// The patch now loaded has this register program, or none. Not a parameter: the
    /// plugin carries it to its instrument and into its saved state.
    Program(Option<ProgramBytes>),
    /// The grains' note is to be captured again from the sound as it stands (the panel's
    /// RECAPTURE button, and a patch chosen while grains are on). Not a parameter.
    Capture,
}

/// A register program as the editor passes it on: bytes it does not look into.
pub const PROGRAM_BYTES: usize = 504;
pub type ProgramBytes = [u8; PROGRAM_BYTES];

/// The register program that belongs to the sound in hand, and whether its notes play it.
/// With `on` false the sound is its knobs alone and `held` waits to be switched back on.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct ProgramChoice {
    pub held: Option<ProgramBytes>,
    pub on: bool,
}

impl ProgramChoice {
    /// The program the instrument should play.
    pub fn in_use(&self) -> Option<ProgramBytes> {
        self.held.filter(|_| self.on)
    }
}

/// What the plugin keeps while the window is closed, apart from the parameter values: the
/// program of the sound in hand and the tune whose instruments are in the patch list.
/// Never locked on an audio thread.
#[derive(Default)]
pub struct Kept {
    program: Mutex<ProgramChoice>,
    tune: Mutex<Option<Tune>>,
    /// The file the tune was read from, for its other subsongs and the panel's export.
    /// Not saved with a project.
    source: Mutex<Option<Arc<TuneFile>>>,
    /// Where the sound in hand came from if it is a tune's: the instrument's name and the tune's title
    /// on two lines, or empty. Saved with the project, so the panel can say what a
    /// reloaded project holds when the patch list is gone.
    label: Mutex<String>,
}

impl Kept {
    pub fn new(program: ProgramChoice) -> Kept {
        Kept { program: Mutex::new(program), tune: Mutex::new(None), source: Mutex::new(None), label: Mutex::new(String::new()) }
    }

    /// For the plugin, when a project loads; for the editor, when a patch is chosen.
    pub fn set_label(&self, label: &str) {
        if let Ok(mut held) = self.label.lock() {
            held.clear();
            held.push_str(label);
        }
    }

    /// For the plugin, when a project loads.
    pub fn set_program(&self, choice: ProgramChoice) {
        if let Ok(mut program) = self.program.lock() {
            *program = choice;
        }
    }
}

/// State shared between the plugin and the window.
pub struct Shared {
    /// Normalized parameter values by parameter index, as `f64` bits. Written by the
    /// plugin when the host changes a parameter and by the window when the user does.
    values: Arc<[AtomicU64]>,
    /// The factory patch last chosen. Owned by the plugin, so it outlives the window.
    patch: Arc<AtomicUsize>,
    /// Owned by the plugin, so it outlives the window.
    kept: Arc<Kept>,
    gestures: Mutex<Vec<Gesture>>,
}

impl Shared {
    pub fn new(values: Arc<[AtomicU64]>, patch: Arc<AtomicUsize>, kept: Arc<Kept>) -> Arc<Shared> {
        Arc::new(Shared { values, patch, kept, gestures: Mutex::new(Vec::with_capacity(128)) })
    }

    pub fn program(&self) -> ProgramChoice {
        self.kept.program.lock().map(|choice| *choice).unwrap_or_default()
    }

    /// The tune whose instruments the patch list had when the window last closed.
    fn tune(&self) -> Option<Tune> {
        self.kept.tune.lock().ok().and_then(|tune| tune.clone())
    }

    fn set_tune(&self, tune: Tune) {
        if let Ok(mut kept) = self.kept.tune.lock() {
            *kept = Some(tune);
        }
    }

    fn clear_tune(&self) {
        if let Ok(mut kept) = self.kept.tune.lock() {
            *kept = None;
        }
        self.set_source(None);
    }

    /// The label of the sound in hand: see [Kept].
    pub fn label(&self) -> String {
        self.kept.label.lock().map(|label| label.clone()).unwrap_or_default()
    }

    /// The file the tune in the patch list was read from, if it was a `.sid` file.
    fn source(&self) -> Option<Arc<TuneFile>> {
        self.kept.source.lock().ok().and_then(|source| source.clone())
    }

    fn set_source(&self, source: Option<Arc<TuneFile>>) {
        if let Ok(mut kept) = self.kept.source.lock() {
            *kept = source;
        }
    }

    /// As [Shared::program], but None instead of waiting if the window has it in hand.
    /// For a synth thread that must not stall.
    pub fn try_program(&self) -> Option<ProgramChoice> {
        self.kept.program.try_lock().ok().map(|choice| *choice)
    }

    fn set_program(&self, choice: ProgramChoice) {
        self.kept.set_program(choice);
    }

    /// The patch last chosen with the selector, by its position in [EditorParams::patches].
    pub fn patch(&self) -> usize {
        self.patch.load(Ordering::Relaxed)
    }

    fn set_patch(&self, patch: usize) {
        self.patch.store(patch, Ordering::Relaxed);
    }

    pub fn value(&self, index: usize) -> f64 {
        self.values.get(index).map_or(0.0, |v| f64::from_bits(v.load(Ordering::Relaxed)))
    }

    fn set_value(&self, index: usize, value: f64) {
        if let Some(slot) = self.values.get(index) {
            slot.store(value.to_bits(), Ordering::Relaxed);
        }
    }

    fn push(&self, gesture: Gesture) {
        if let Ok(mut queue) = self.gestures.lock() {
            queue.push(gesture);
        }
    }

    /// Hands every queued gesture to `each`, in order. Call on the host's main thread.
    pub fn drain_gestures(&self, mut each: impl FnMut(Gesture)) {
        // Taken out first, so the lock is not held while the host is called.
        let pending = match self.gestures.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => return,
        };
        for gesture in pending {
            each(gesture);
        }
    }
}

/// One parameter as the editor needs it. Its position in [EditorParams::infos] is its
/// index in the shared value table.
#[derive(Clone, Copy)]
pub struct ParamInfo {
    /// The host's parameter ID, reported in gestures.
    pub id: u32,
    pub title: &'static str,
    /// Normalized default, for double-click reset.
    pub default: f64,
    /// Number of steps above the minimum; values snap to `n / steps`.
    pub steps: u32,
}

/// For [EditorParams::load_tune]: the subsong the file itself names as the one to start
/// with. A file of many subsongs is often a game's, most of them sound effects, and the
/// music is where its header says.
pub const START_SONG: u32 = u32::MAX;

/// Which parameter index each control of a voice row edits.
#[derive(Clone, Copy)]
pub struct VoiceMap {
    pub wave: usize,
    pub tune: usize,
    /// Cents on top of the tune.
    pub fine: usize,
    pub width: usize,
    pub attack: usize,
    pub decay: usize,
    pub sustain: usize,
    pub release: usize,
    /// Whether the voice goes through the filter.
    pub filter: usize,
    /// Whether the voice before it modulates it, by ring or by sync. That voice then
    /// plays no notes.
    pub ring: usize,
    pub sync: usize,
}

/// Which parameter index each control of the grains page edits.
#[derive(Clone, Copy, Default)]
pub struct GrainMap {
    pub on: usize,
    pub length: usize,
    pub density: usize,
    pub scatter: usize,
    pub place: usize,
    pub scan: usize,
    pub attack: usize,
    pub detune: usize,
    pub once: usize,
}

/// Which parameter index each control of the panel edits.
#[derive(Clone, Copy)]
pub struct ParamMap {
    pub model: usize,
    pub level: usize,
    pub cutoff: usize,
    pub resonance: usize,
    pub low_pass: usize,
    pub band_pass: usize,
    pub high_pass: usize,
    pub vibrato_rate: usize,
    pub vibrato_depth: usize,
    pub vibrato_delay: usize,
    pub sweep_rate: usize,
    pub sweep_depth: usize,
    pub arp: usize,
    pub arp_speed: usize,
    pub bend_range: usize,
    /// Where the pitch of a voice with ring or sync starts, and how long it sweeps.
    pub pitch_sweep: usize,
    pub pitch_sweep_time: usize,
    /// Whether a note played over one held note is tied to it.
    pub legato: usize,
    /// Whether a note on a voice that still sounds starts on time.
    pub tight: usize,
    /// Whether a key plays the three voice rows together.
    pub stack: usize,
    /// How many chips play, and how far they are spread over left and right.
    pub chips: usize,
    pub spread: usize,
    /// The instrument as grains: the second page.
    pub grains: GrainMap,
    pub voices: [VoiceMap; 3],
}

/// A factory patch: the normalized value it gives each parameter index it sets.
#[derive(Clone)]
pub struct PatchInfo {
    pub name: String,
    pub values: Vec<(usize, f64)>,
    /// The register program its notes play on top of the values: a patch from a tune.
    pub program: Option<ProgramBytes>,
}

/// The plugin's parameters, as handed to the editor.
#[derive(Clone)]
pub struct EditorParams {
    pub infos: Vec<ParamInfo>,
    pub map: ParamMap,
    /// Factory patches, in selector order. May be empty: then there is no selector.
    pub patches: Vec<PatchInfo>,
    /// The grains page's presets, in button order: a name and the grain settings it
    /// sets (no program). May be empty: then there are no buttons.
    pub grain_presets: Vec<PatchInfo>,
    /// Starts reading the bytes of a file dropped on the panel as a tune, whose instruments
    /// the selector then lists after the factory patches. None where there is nothing to
    /// read them with.
    /// The number is the subsong, 0 the first, or [START_SONG].
    pub load_tune: Option<fn(&[u8], u32) -> Result<Box<dyn TuneJob>, String>>,
    /// A Sidplayer `.mus` file and the `.str` file beside it as one tune of six voices, or
    /// None if either is not one. None where tunes cannot be loaded.
    pub join_tune: Option<fn(&[u8], &[u8]) -> Option<Vec<u8>>>,
    /// Starts exporting a `.sid` file's bytes as the archive the web page's export makes.
    /// None where there is nothing to make it with.
    /// The numbers are the subsong, 0 the first, and how many seconds from its start.
    pub export_tune: Option<fn(&[u8], u32, f64) -> Result<Box<dyn ExportJob>, String>>,
    /// Starts playing a `.sid` file's subsong (0 the first) at a sample rate. None where
    /// there is nothing to play it with.
    pub play_tune: Option<fn(&[u8], u32, u32) -> Result<Box<dyn PreviewJob>, String>>,
    /// The text for a parameter index and normalized value.
    pub display: fn(usize, f64) -> String,
}

/// What a dropped tune gave: its title and its instruments as patches, of which a tune
/// that only plays samples has none.
#[derive(Clone)]
pub struct Tune {
    pub title: String,
    pub patches: Vec<PatchInfo>,
    /// How many subsongs the file has, at least 1, and which of them the patches are
    /// from, 0 the first.
    pub songs: u32,
    pub song: u32,
    /// The chip the file asks for, as the chip model parameter's choice from 0, if it asks
    /// for one.
    pub chip: Option<usize>,
    /// The file is for an NTSC machine. Its patches are for the plugin's PAL chip all the
    /// same; the footer says so that the header's PAL is not read as the tune's.
    pub ntsc: bool,
    /// Sidplayer music of two files, six voices: how the two play together is assumed, not
    /// measured, and the panel says so.
    pub six: bool,
}

/// A `.sid` file as it was dropped: what it holds, for reading another of its subsongs,
/// and where it lies if it came from a disk, for the export.
pub struct TuneFile {
    pub path: Option<std::path::PathBuf>,
    pub bytes: Vec<u8>,
}

/// A tune playing, for the user to hear which one it is: the tune's own code on the chip.
pub trait PreviewJob: Send {
    /// The next samples. Never called on an audio thread. An error ends the playing.
    fn render(&mut self, out: &mut [f32]) -> Result<(), String>;
    /// The tune's chip at the end of the last render, for the back of the panel: its
    /// registers as last written.
    fn registers(&self) -> [u8; 25];
    /// Its envelope levels then, if the job knows them.
    fn envelopes(&self) -> Option<[u8; 3]> {
        None
    }
    /// Goes on with the tune on another chip: the chip model parameter's choice, from 0.
    fn set_model(&mut self, choice: usize);
    /// The chip model it plays on, as the panel writes it.
    fn model(&self) -> &'static str;
    /// The one the tune's file asks for, if it asks for one.
    fn made_for(&self) -> Option<&'static str> {
        None
    }
}

/// Exporting a tune takes some seconds, so it is done a slice at a time as reading is.
pub trait ExportJob: Send {
    /// Does a slice of the work. Returns how far it has come, 0 to 1; at 1
    /// [ExportJob::finish] is due.
    fn step(&mut self) -> f32;
    /// The archive's bytes. May take a second or two.
    fn finish(self: Box<Self>) -> Result<Vec<u8>, String>;
}

/// Reading a tune takes a second or two, so it is done a slice at a time between
/// pictures, and the panel shows how far it has come.
pub trait TuneJob: Send {
    /// Does a slice of the work, some tens of milliseconds at most. Returns how far it
    /// has come, 0 to 1; at 1 [TuneJob::finish] is due.
    fn step(&mut self) -> f32;
    fn finish(self: Box<Self>) -> Result<Tune, String>;
}
