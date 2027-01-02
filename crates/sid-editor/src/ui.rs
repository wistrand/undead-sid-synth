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

use crate::monitor::{Chip, Frame, Monitor, REGISTERS};
use crate::panel::back::{turn, Inside, MARK_MS};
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
/// How long the panel takes to turn over.
const TURN_MS: u32 = 420;
/// How long the change between the voices' page and the grains page takes.
const PAGE_MS: u32 = 520;
/// How long the dots on the back's lines take to move a pixel.
const FLOW_MS: u32 = 40;
/// The time between ticks, for a caller that does not say.
const TICK_MS: u32 = 33;
/// With no block from the audio side for this long, nothing is sounding.
const QUIET_MS: u32 = 250;
/// Samples of a playing tune between two looks at its chip: 12 ms, less than the 20 ms
/// most tunes take for a step.
const PREVIEW_SLICE: usize = 512;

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
/// Characters of a footer message that fit between the patch name and the controls at
/// the footer's right end.
const MESSAGE_CHARS: usize = 28;
/// How long after a press on the subsong stepper the subsong is read: a third of a
/// second at the usual sixty ticks a second.
const SONG_WAIT_TICKS: u32 = 20;
/// No tune file comes near this; a larger file is not read.
pub const MAX_TUNE_BYTES: u64 = 1 << 20;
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
    /// Whether the pointer is over the window.
    pointer_in: bool,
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
    /// Whether the back is up: the chip at work. Not saved; a window opens on the front.
    back: bool,
    /// Milliseconds until a turn to the side in `back` is over.
    turning: u32,
    /// Milliseconds left of a page change, and the picture of the page that goes.
    paging: u32,
    page_from: Vec<u32>,
    /// The chip the back shows, what it holds, how long each register that
    /// changed stays lit, and for how long there has been sound: the dots on the lines.
    inside: usize,
    chip: Chip,
    marks: [u16; REGISTERS],
    flow: u32,
    /// The monitor's sample count at the last tick, and for how long it has not moved.
    heard: usize,
    quiet: u32,
    /// When the last tick was, if the caller said: [Ui::tick_at].
    ticked: Option<u64>,
    /// The pointer is on the logo, or on one of the back's chip choosers.
    over_logo: bool,
    over_chip: Option<usize>,
    /// The web page's build, for the back: [Ui::set_page_build].
    page_build: String,
    /// A digest of what the last frame showed, to redraw only on change.
    drawn: Option<u64>,
    /// How many of the panel's patches are the factory's; a dropped tune's follow them.
    factory: usize,
    /// What the last dropped file did, shown in the footer until the next press.
    message: Option<String>,
    /// The pointer is on the program switch.
    over_program: bool,
    /// A dropped tune being read, with the file's name, and the file itself if it is a
    /// `.sid` file from a disk: what the export button then exports.
    job: Option<(String, Box<dyn crate::TuneJob>, Option<Arc<crate::TuneFile>>)>,
    /// An export in progress, the name its archive gets (without `.zip`), and whether its
    /// last step is due.
    export: Option<(Box<dyn crate::ExportJob>, String, bool)>,
    /// The subsong the patch list is from, 0 the first, and how many the file has.
    song: (u32, u32),
    /// The arrow of the subsong stepper the pointer is on.
    over_song: Option<i32>,
    /// The subsong stepped to, until its instruments are in the list.
    reading_song: Option<u32>,
    /// Ticks until the subsong stepped to is read: presses in quick succession go
    /// through the subsongs without each of them being read.
    song_wait: u32,
    /// The tune playing, for the user to hear which one it is, and room for its samples.
    preview: Option<Box<dyn crate::PreviewJob>>,
    preview_block: Vec<f32>,
    /// The tune's chip as its samples were rendered: after how many of them, its
    /// registers, and its envelope levels if they are known. Kept until they are heard.
    preview_steps: std::collections::VecDeque<(usize, [u8; REGISTERS], Option<[u8; 3]>)>,
    /// How many of the tune's samples went to the audio side, and how many of those that
    /// it took it still holds back: see [Ui::set_preview_held].
    preview_sent: usize,
    preview_held: usize,
    /// The last step that was heard.
    preview_chip: (Chip, bool),
    /// Whether the back shows the tune's chip, and not the instrument's.
    inside_tune: bool,
    /// The pointer is on the play button.
    over_play: bool,
    /// The pointer is on the button to the other page, or on the grains page's RECAPTURE.
    over_page: bool,
    over_capture: bool,
    over_preset: Option<usize>,
    /// The grains left out for want of a chip: the audio side's count as last read, those
    /// counted in the second under way with its milliseconds, and the last whole second's.
    drops_seen: Option<u64>,
    drops_now: (u32, u32),
    drops_shown: u32,
    /// Which of the panel's export lengths is chosen, and whether the pointer is on it.
    export_length: usize,
    over_length: bool,
    /// The pointer is on the export button.
    over_export: bool,
    /// The title of the tune whose instruments are in the patch list. Stays on the panel.
    tune: Option<String>,
    /// Counts changes the values do not show: a new patch list, a new message.
    revision: u64,
    /// How the program switch was last left. A patch that has a program plays it only if
    /// this is set, so a tune's instruments arrive as knobs, which every control works
    /// on, and stepping through them keeps the user's choice.
    program_wanted: bool,
}

/// Does something with a tune. Its file can hold anything, and code that runs into a
/// halting opcode ends in a panic (`mos6502`): caught here, or it would take the editor
/// down, and on macOS and Windows the host with it. Whatever did the work is in an unknown
/// state afterwards: drop it. In the wasm build a panic cannot be caught; there the page
/// deals with it.
fn attempt<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).map_err(|_| "TUNE CANNOT BE PLAYED".to_string())
}

/// The user's documents folder: where the system says it is on Linux
/// (`XDG_DOCUMENTS_DIR` in `user-dirs.dirs`, which a translated desktop sets), else
/// `Documents` in the home folder. None without a home folder.
fn documents() -> Option<std::path::PathBuf> {
    let home = std::path::PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).filter(|home| !home.is_empty())?);
    if cfg!(target_os = "linux") {
        let config = std::env::var_os("XDG_CONFIG_HOME").filter(|path| !path.is_empty()).map_or_else(|| home.join(".config"), std::path::PathBuf::from);
        let listed = std::fs::read_to_string(config.join("user-dirs.dirs")).ok().and_then(|text| {
            let line = text.lines().find_map(|line| line.trim().strip_prefix("XDG_DOCUMENTS_DIR="))?;
            let path = line.trim().trim_matches('"');
            match path.strip_prefix("$HOME/") {
                Some(rest) if !rest.is_empty() => Some(home.join(rest)),
                _ if path.starts_with('/') => Some(std::path::PathBuf::from(path)),
                // `$HOME` alone means the user has no documents folder.
                _ => None,
            }
        });
        if let Some(listed) = listed {
            return Some(listed);
        }
    }
    Some(home.join("Documents"))
}

/// Writes an export to the folder `UndeadSID` in the user's documents, made if it is not
/// there, as `NAME.zip`, or with a number after the name if that file exists: never over
/// a file. One known place, since a tune can lie deep in a collection (user, 2026-12-14).
/// The working directory only if there is no home folder. Returns the file's name.
fn write_export(name: &str, bytes: &[u8]) -> Result<String, String> {
    use std::io::Write;
    let folder = match documents() {
        Some(documents) => {
            let folder = documents.join("UndeadSID");
            std::fs::create_dir_all(&folder).map_err(|error| format!("NOT SAVED: {error}"))?;
            folder
        }
        None => std::path::PathBuf::new(),
    };
    for number in 1..100 {
        let file_name = if number == 1 { format!("{name}.zip") } else { format!("{name}-{number}.zip") };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(folder.join(&file_name)) {
            Ok(mut file) => return file.write_all(bytes).map(|()| file_name).map_err(|error| format!("NOT SAVED: {error}")),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("NOT SAVED: {error}")),
        }
    }
    Err("NOT SAVED: TOO MANY EXPORTS".to_string())
}

/// The one scale both painting and hit testing use: the largest at which the panel fits.
/// A page change, `gone` of it done (0 to 1): `picture` holds the page that arrives and
/// `from` the one that goes. The new page comes in as grains do: short strips of it, each
/// starting at a moment of its own and fading in, until they cover the old one. Where the
/// two pages are alike nothing is seen.
fn grains_in(picture: &mut [u32], from: &[u32], width: usize, gone: f32) {
    // A strip is 4 panel pixels high and 24 to 87 long, whatever the window's size.
    let unit = (width as f32 / crate::WIDTH as f32).max(0.25);
    let hash = |a: u32, b: u32| {
        let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA6B);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2C1B_3C6D);
        h ^ h >> 12
    };
    // A strip starts in the first 60 % of the time and takes 40 % to fade in.
    const STARTS: f32 = 0.6;
    for (row, (line, old)) in picture.chunks_exact_mut(width).zip(from.chunks_exact(width)).enumerate() {
        let band = (row as f32 / (4.0 * unit)) as u32;
        let long = (24 + hash(band, 7) % 64) as f32 * unit;
        let shift = (hash(band, 13) % 97) as f32 * unit;
        let mut strip = u32::MAX;
        let mut share = 0u32;
        for (column, (pixel, old)) in line.iter_mut().zip(old).enumerate() {
            let now = ((column as f32 + shift) / long) as u32;
            if now != strip {
                strip = now;
                let start = (hash(band, strip.wrapping_add(101)) % 1000) as f32 / 1000.0 * STARTS;
                share = (((gone - start) / (1.0 - STARTS)).clamp(0.0, 1.0) * 256.0) as u32;
            }
            if share >= 256 || *pixel == *old {
                continue;
            }
            let (new, was) = (*pixel, *old);
            let mix = |shift: u32| (((new >> shift & 0xFF) * share + (was >> shift & 0xFF) * (256 - share)) >> 8) << shift;
            *pixel = mix(16) | mix(8) | mix(0);
        }
    }
}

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
    /// The build the back names in place of the crate's version: the web page's own number,
    /// which is raised with every change to the page and not only with a release.
    pub fn set_page_build(&mut self, build: &str) {
        self.page_build = build.chars().filter(char::is_ascii_graphic).take(16).collect();
    }

    /// `width` and `height` are the window's size in device pixels. Without a `monitor`
    /// the scope stays empty and the keyboards play nothing.
    pub fn new(shared: Arc<Shared>, params: EditorParams, monitor: Option<Arc<Monitor>>, width: u32, height: u32) -> Ui {
        let factory = params.patches.len();
        // A tune dropped before the window was last closed is still in the list.
        let mut params = params;
        let kept = shared.tune();
        let song = kept.as_ref().map_or((0, 1), |tune| (tune.song, tune.songs.max(1)));
        if let Some(tune) = &kept {
            params.patches.extend(tune.patches.iter().cloned());
        }
        Ui {
            factory,
            page_build: String::new(),
            message: None,
            over_program: false,
            job: None,
            tune: kept.map(|tune| tune.title),
            revision: 0,
            // A program that is playing (from the project, or left on before the window
            // closed) was wanted.
            program_wanted: shared.program().on,
            shared,
            panel: Panel::new(params),
            monitor,
            width,
            height,
            backdrop: Vec::new(),
            scratch: Vec::new(),
            pointer: (0.0, 0.0),
            pointer_in: false,
            hover: None,
            drag: None,
            last_press: None,
            frame: None,
            button_down: false,
            key: None,
            typed: Vec::with_capacity(MAX_TYPED),
            base: BASE_NOTE,
            drawn: None,
            export: None,
            over_export: false,
            song,
            over_song: None,
            reading_song: None,
            song_wait: 0,
            preview: None,
            preview_block: Vec::new(),
            over_play: false,
            over_page: false,
            over_capture: false,
            over_preset: None,
            drops_seen: None,
            drops_now: (0, 0),
            drops_shown: 0,
            export_length: 0,
            over_length: false,
            back: false,
            turning: 0,
            paging: 0,
            page_from: Vec::new(),
            inside: 0,
            chip: Chip::SILENT,
            marks: [0; REGISTERS],
            flow: 0,
            heard: 0,
            quiet: 0,
            ticked: None,
            preview_steps: Default::default(),
            preview_sent: 0,
            preview_held: 0,
            preview_chip: (Chip::SILENT, false),
            inside_tune: false,
            over_logo: false,
            over_chip: None,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
        self.backdrop = Vec::new();
        self.drawn = None;
    }

    /// [Ui::tick] at a time in milliseconds, on the clock of [Ui::button]: what moves by
    /// itself then takes as long on every screen.
    pub fn tick_at(&mut self, now_ms: u64) {
        let passed = self.ticked.map_or(TICK_MS, |before| now_ms.saturating_sub(before).min(100) as u32);
        self.ticked = Some(now_ms);
        self.advance(passed);
    }

    /// Takes the newest monitor picture. Call at the frame rate, then ask [Ui::stale].
    pub fn tick(&mut self) {
        self.advance(TICK_MS);
    }

    fn advance(&mut self, passed: u32) {
        self.frame = self.monitor.as_ref().map(|monitor| monitor.frame(SCOPE_HALF));
        self.count_drops(passed);
        self.paging = self.paging.saturating_sub(passed);
        if self.paging == 0 && !self.page_from.is_empty() {
            self.page_from = Vec::new();
        }
        self.look_inside(passed);
        if self.song_wait > 0 {
            self.song_wait -= 1;
            if self.song_wait == 0 {
                self.read_song();
            }
        }
        self.read_tune();
        self.export_more();
        self.feed_preview();
    }

    /// What the back shows, at the frame rate: only while it can be seen.
    fn look_inside(&mut self, passed: u32) {
        self.hear_preview();
        if self.turning > 0 {
            self.turning = self.turning.saturating_sub(passed);
            if self.turning == 0 && self.pointer_in {
                // The pointer may have moved, or be on something of this side.
                self.hover = self.hit();
                self.look_under();
            }
        }
        if !self.back && self.turning == 0 {
            return;
        }
        // Another chip than last time: a tune started or ended, or the chip was taken away.
        if self.inside_tune != self.preview.is_some() || self.inside >= self.chips_playing() {
            self.look_at();
        }
        let chip = self.chip_now();
        for (mark, (now, before)) in self.marks.iter_mut().zip(chip.registers.iter().zip(&self.chip.registers)) {
            *mark = if now != before { MARK_MS } else { mark.saturating_sub(passed as u16) };
        }
        self.chip = chip;
        // The dots stand still when a host stops calling the audio side: what the chip was
        // last seen at stays, and is not sounding.
        let heard = self.monitor.as_ref().map_or(0, |monitor| monitor.heard());
        self.quiet = if heard == self.heard { self.quiet.saturating_add(passed) } else { 0 };
        self.heard = heard;
        if self.quiet < QUIET_MS && chip.envelopes.iter().any(|level| *level > 0) {
            self.flow = self.flow.wrapping_add(passed);
        }
    }

    /// The chip the back is about: the tune's while one plays, else the instrument's.
    fn chip_now(&self) -> Chip {
        if self.preview.is_some() {
            return self.preview_chip.0;
        }
        self.monitor.as_ref().map_or(Chip::SILENT, |monitor| monitor.chip(self.inside))
    }

    /// Starts over with the chip the back is about: nothing on it has just changed.
    fn look_at(&mut self) {
        self.inside_tune = self.preview.is_some();
        self.inside = self.inside.min(self.chips_playing() - 1);
        self.chip = self.chip_now();
        self.marks = [0; REGISTERS];
    }

    /// How many samples of the playing tune the audio side took and has not played: the
    /// page's audio thread keeps some. Zero for a host, which plays what it takes.
    pub fn set_preview_held(&mut self, samples: usize) {
        self.preview_held = samples;
    }

    /// Moves on to the state of the tune's chip that is heard now.
    fn hear_preview(&mut self) {
        let Some(monitor) = &self.monitor else {
            return;
        };
        let heard = self.preview_sent.saturating_sub(monitor.preview_waiting()).saturating_sub(self.preview_held);
        while self.preview_steps.front().is_some_and(|(at, ..)| *at <= heard) {
            if let Some((_, registers, levels)) = self.preview_steps.pop_front() {
                // Without levels an open gate stands in for one.
                let envelopes = levels.unwrap_or_else(|| std::array::from_fn(|voice| if registers[voice * 7 + 4] & 1 != 0 { 255 } else { 0 }));
                self.preview_chip = (Chip { registers, envelopes }, levels.is_some());
            }
        }
    }

    fn chips_playing(&self) -> usize {
        let param = self.panel.params.map.chips;
        let steps = self.panel.params.infos.get(param).map_or(0, |info| info.steps);
        (self.shared.value(param) * steps as f64).round() as usize + 1
    }

    /// The pointer's position if the front is up and still.
    fn front(&self) -> Option<(i32, i32)> {
        self.logical().filter(|_| !self.back && self.turning == 0)
    }

    fn on_page_button(&self) -> bool {
        self.front().is_some_and(|(x, y)| self.panel.page_hit(x, y))
    }

    /// Follows the audio side's count of grains left out, a second at a time.
    fn count_drops(&mut self, passed: u32) {
        let word = self.monitor.as_ref().map_or(0, |monitor| monitor.grains()[0]);
        if word >> 63 == 0 {
            (self.drops_seen, self.drops_now, self.drops_shown) = (None, (0, 0), 0);
            return;
        }
        let count = word >> 48 & 0x7FFF;
        // The count goes round at 15 bits, and starts again with a newly captured note.
        let more = match self.drops_seen {
            Some(seen) if count >= seen => count - seen,
            Some(seen) if seen - count > 0x4000 => count + 0x8000 - seen,
            _ => 0,
        };
        self.drops_seen = Some(count);
        self.drops_now = (self.drops_now.0 + more as u32, self.drops_now.1 + passed);
        if self.drops_now.1 >= 1000 {
            (self.drops_shown, self.drops_now) = (self.drops_now.0, (0, 0));
        }
    }

    fn on_preset(&self) -> Option<usize> {
        self.front().and_then(|(x, y)| self.panel.preset_hit(x, y))
    }

    fn on_capture_button(&self) -> bool {
        self.front().is_some_and(|(x, y)| self.panel.capture_hit(x, y))
    }

    fn on_logo(&self) -> bool {
        self.turning == 0 && self.logical().is_some_and(|(x, y)| self.panel.logo_hit(x, y))
    }

    /// The chooser of a chip that plays.
    fn on_chooser(&self) -> Option<usize> {
        let (x, y) = self.logical().filter(|_| self.back && self.turning == 0 && self.preview.is_none())?;
        self.panel.chooser_hit(x, y).filter(|chip| *chip < self.chips_playing())
    }

    /// Whether a dropped tune is being read: [Ui::tick] may then queue gestures.
    pub fn reading(&self) -> bool {
        self.job.is_some() || self.export.is_some() || self.song_wait > 0
    }

    /// One more slice of reading a dropped tune, for a caller whose ticks are far apart.
    pub fn read_more(&mut self) {
        self.read_tune();
        self.export_more();
    }

    /// A slice of an export, if one runs. The footer says how far it has come and, at the
    /// end, the archive's name: it is in `UndeadSID` in the user's documents ([write_export]).
    fn export_more(&mut self) {
        let Some((job, _, last)) = self.export.as_mut() else {
            return;
        };
        if !*last {
            let progress = match attempt(|| job.step()) {
                Ok(progress) => progress,
                Err(error) => {
                    self.export = None;
                    self.say(error);
                    return;
                }
            };
            if progress < 1.0 {
                self.say(format!("{}% EXPORTING", (progress.max(0.0) * 100.0) as u32));
            } else {
                // The last step can take a second or two: say so before it starts.
                *last = true;
                self.say("EXPORTING: WRITING".to_string());
            }
            return;
        }
        let Some((job, name, _)) = self.export.take() else {
            return;
        };
        let written = attempt(|| job.finish()).and_then(|finished| finished).and_then(|bytes| write_export(&name, &bytes));
        match written {
            Ok(name) => self.say(format!("SAVED {name}")),
            Err(error) => self.say(error),
        }
    }

    /// Starts exporting the tune in the patch list, if its file is known and no export
    /// runs already.
    fn start_export(&mut self) {
        if self.export.is_some() {
            return;
        }
        let (Some(source), Some(export)) = (self.shared.source(), self.panel.params.export_tune) else {
            return;
        };
        let Some(path) = &source.path else {
            return;
        };
        // Named after the tune's file, and after the subsong if the file has several.
        let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_else(|| "tune".to_string());
        let name = if self.song.1 > 1 { format!("{stem}-{}-export", self.song.0 + 1) } else { format!("{stem}-export") };
        let minutes = crate::panel::EXPORT_MINUTES[self.export_length % crate::panel::EXPORT_MINUTES.len()];
        match attempt(|| export(&source.bytes, self.song.0, minutes as f64 * 60.0)).and_then(|started| started) {
            Ok(job) => {
                self.export = Some((job, name, false));
                self.say("0% EXPORTING".to_string());
            }
            Err(error) => self.say(error),
        }
    }

    /// Whether the export button is on the panel: a tune from a file is in the patch list.
    fn can_export(&self) -> bool {
        self.panel.params.export_tune.is_some() && self.shared.source().is_some_and(|source| source.path.is_some())
    }

    /// Whether the play button is on the panel: the tune's file is at hand and there is
    /// an audio side to hear it through.
    fn can_play(&self) -> bool {
        self.panel.params.play_tune.is_some() && self.monitor.is_some() && self.tune.is_some() && self.shared.source().is_some()
    }

    fn on_play_button(&self) -> bool {
        self.can_play() && self.front().is_some_and(|(x, y)| self.panel.play_hit(x, y))
    }

    /// Whether the tune is playing.
    pub fn playing(&self) -> bool {
        self.preview.is_some()
    }

    /// Starts playing a subsong of the tune in the patch list from its start, in place of
    /// what was playing.
    fn start_preview(&mut self, song: u32) {
        self.stop_preview();
        let (Some(source), Some(play), Some(monitor)) = (self.shared.source(), self.panel.params.play_tune, &self.monitor) else {
            return;
        };
        match attempt(|| play(&source.bytes, song, monitor.sample_rate())).and_then(|started| started) {
            Ok(mut job) => {
                let model = self.model_choice();
                job.set_model(model);
                monitor.set_preview_level(self.level());
                monitor.preview_start();
                self.preview_steps.clear();
                self.preview_sent = 0;
                self.preview_held = 0;
                self.preview_chip = (Chip::SILENT, false);
                // It plays on the chip the panel has. Say so if that is not the tune's.
                let other = job.made_for().filter(|made_for| *made_for != job.model());
                self.preview = Some(job);
                self.revision += 1;
                self.feed_preview();
                if let Some(made_for) = other.filter(|_| self.preview.is_some()) {
                    self.say(format!("THE TUNE IS FOR THE {made_for}"));
                }
            }
            Err(error) => self.say(error),
        }
    }

    /// The chip model parameter's choice, from 0, and the output level from 0 to 1.
    fn model_choice(&self) -> usize {
        let param = self.panel.params.map.model;
        let steps = self.panel.params.infos.get(param).map_or(0, |info| info.steps);
        (self.shared.value(param) * steps as f64).round() as usize
    }

    fn level(&self) -> f32 {
        self.shared.value(self.panel.params.map.level) as f32
    }

    /// Ends the tune's playing. What is on its way to the audio side is not played.
    fn stop_preview(&mut self) {
        if self.preview.take().is_some() {
            self.revision += 1;
        }
        if let Some(monitor) = &self.monitor {
            monitor.preview_stop();
        }
    }

    /// Renders the playing tune a quarter of a second ahead of the audio side, which
    /// takes it from the monitor. Called at every tick; a tick that comes late is heard
    /// as a gap, nothing worse.
    fn feed_preview(&mut self) {
        let (level, model) = (self.level(), self.model_choice());
        let (Some(job), Some(monitor)) = (self.preview.as_mut(), &self.monitor) else {
            return;
        };
        monitor.set_preview_level(level);
        let ahead = (monitor.sample_rate() as usize / 4).min(crate::monitor::PREVIEW_RING / 2);
        let waiting = monitor.preview_waiting();
        if waiting >= ahead {
            return;
        }
        self.preview_block.clear();
        self.preview_block.resize(ahead - waiting, 0.0);
        // In slices, for the back to have the chip's state at each of them.
        let mut at = self.preview_sent;
        // The panel's chip, also when it changes under way.
        let changed = attempt(|| job.set_model(model));
        let rendered = changed.and_then(|()| self.preview_block.chunks_mut(PREVIEW_SLICE).try_for_each(|slice| {
            attempt(|| job.render(slice)).and_then(|rendered| rendered)?;
            at += slice.len();
            self.preview_steps.push_back((at, job.registers(), job.envelopes()));
            Ok::<(), String>(())
        }));
        match rendered {
            Ok(()) => {
                self.preview_sent += monitor.preview_push(&self.preview_block);
            }
            Err(_) => {
                self.stop_preview();
                self.say("THE TUNE STOPPED".to_string());
            }
        }
    }

    /// Whether the subsong stepper is on the panel: the tune in the patch list has more
    /// than one subsong and its file is at hand.
    fn can_step_song(&self) -> bool {
        self.song.1 > 1 && self.tune.is_some() && self.shared.source().is_some()
    }

    fn on_song_arrow(&self) -> Option<i32> {
        let (x, y) = self.front()?;
        self.panel.song_hit(x, y).filter(|_| self.can_step_song())
    }

    /// The subsong the patch list is from, 0 the first.
    pub fn song(&self) -> u32 {
        self.song.0
    }

    /// Goes to the next or the previous subsong of the tune in the patch list, around
    /// the ends. The stepper shows it and a playing tune plays it at once; its
    /// instruments are read a moment later, if no further press came, and replace the
    /// list when [Ui::tick] has read them through. Until then, and if they cannot be
    /// read, the list stays as it is.
    fn step_song(&mut self, step: i32) {
        if self.shared.source().is_none() {
            return;
        }
        // From the subsong stepped to, if one is: two presses go two subsongs on.
        let (from, songs) = (self.reading_song.unwrap_or(self.song.0), self.song.1.max(1));
        let song = (from as i64 + step as i64).rem_euclid(songs as i64) as u32;
        // A reading under way is of a subsong no longer wanted.
        self.job = None;
        self.reading_song = Some(song);
        self.song_wait = SONG_WAIT_TICKS;
        self.say(format!("SONG {} OF {songs}", song + 1));
        // A tune that plays goes on with the subsong stepped to, at once: the quickest
        // way to hear which one it is.
        if self.preview.is_some() {
            self.start_preview(song);
        }
    }

    /// Starts reading the subsong stepped to.
    fn read_song(&mut self) {
        let (Some(source), Some(load), Some(song)) = (self.shared.source(), self.panel.params.load_tune, self.reading_song) else {
            self.reading_song = None;
            return;
        };
        let name = format!("SONG {} OF {}", song + 1, self.song.1.max(1));
        match attempt(|| load(&source.bytes, song)).and_then(|started| started) {
            Ok(job) => {
                self.say(format!("0% READING {name}"));
                self.job = Some((name, job, Some(source)));
            }
            Err(error) => {
                self.reading_song = None;
                self.revision += 1;
                self.say(error);
            }
        }
    }

    fn on_length_button(&self) -> bool {
        self.can_export() && self.front().is_some_and(|(x, y)| self.panel.length_hit(x, y))
    }

    fn on_export_button(&self) -> bool {
        self.can_export() && self.front().is_some_and(|(x, y)| self.panel.export_hit(x, y))
    }

    /// A slice of reading a dropped tune, if one is being read. The footer says how far
    /// it has come; at the end the tune's instruments are in the patch list.
    fn read_tune(&mut self) {
        let Some((name, job, _)) = self.job.as_mut() else {
            return;
        };
        let progress = match attempt(|| job.step()) {
            Ok(progress) => progress,
            Err(error) => {
                self.job = None;
                self.reading_song = None;
                self.say(error);
                return;
            }
        };
        if progress < 1.0 {
            let text = format!("{}% READING {name}", (progress.max(0.0) * 100.0) as u32);
            self.say(text);
            return;
        }
        let Some((name, job, source)) = self.job.take() else {
            return;
        };
        // A new file, not another subsong of the one at hand.
        let imported = self.reading_song.take().is_none();
        match attempt(|| job.finish()).and_then(|finished| finished) {
            Ok(tune) if tune.patches.is_empty() && source.is_none() => self.say("NO INSTRUMENT FOUND".to_string()),
            Ok(tune) => {
                let count = tune.patches.len();
                let title: String = if tune.title.trim().is_empty() { name } else { tune.title }.chars().take(32).collect();
                self.panel.params.patches.truncate(self.factory);
                self.panel.params.patches.extend(tune.patches.iter().cloned());
                // The chip the tune was made for, once: after that the panel's is the user's.
                if let Some(chip) = tune.chip.filter(|chip| imported && *chip != self.model_choice()) {
                    let param = self.panel.params.map.model;
                    let steps = self.panel.params.infos.get(param).map_or(1, |info| info.steps.max(1));
                    self.click(param, chip as f64 / steps as f64);
                }
                // Before the patch is chosen: its label holds the title.
                self.tune = Some(title.clone());
                if count > 0 {
                    self.select_patch(self.factory);
                    // Six voices: said in place of the title, which the patch's label shows; the line has no room for both.
                    self.say(if tune.six { format!("6 VOICES (ASSUMED): {count}") } else { format!("{count} FROM {title}{}", if tune.ntsc { ", NTSC" } else { "" }) });
                } else {
                    // A tune that only plays samples: there is nothing for the list, but it
                    // can be played. An instrument of the tune before is gone from the list.
                    if self.shared.patch() >= self.factory {
                        self.select_patch(0);
                    }
                    self.say(if self.panel.params.play_tune.is_some() { "NO INSTRUMENTS, TRY PLAY" } else { "NO INSTRUMENT FOUND" }.to_string());
                }
                self.song = (tune.song, tune.songs.max(1));
                self.shared.set_tune(crate::Tune { title, patches: tune.patches, songs: tune.songs, song: tune.song, chip: tune.chip, ntsc: tune.ntsc, six: tune.six });
                // The export is of the tune now in the list, or of none.
                self.shared.set_source(source);
                self.export = None;
            }
            Err(error) => self.say(error),
        }
    }

    /// Whether the picture differs from the one last drawn: host automation, the user's
    /// own edits, or a new monitor picture. Silence costs no redraws.
    pub fn stale(&self) -> bool {
        self.drawn != Some(self.digest())
    }

    /// Draws the window into `target`, `0x00RRGGBB` per pixel, row by row. Returns false
    /// and draws nothing if `target` is smaller than the window, or the window has no area.
    pub fn draw(&mut self, target: &mut [u32]) -> bool {
        let (width, height) = (self.width as usize, self.height as usize);
        // A window without an area has nothing to draw, and the panel is never below 1x1.
        if width == 0 || height == 0 || target.len() < width * height {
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
        // The side that shows: past the middle of a turn it is the one turned to.
        let gone = 1.0 - self.turning as f32 / TURN_MS as f32;
        let turned = gone * gone * (3.0 - 2.0 * gone);
        let back = self.back == (turned >= 0.5);
        if !back {
            self.scratch.copy_from_slice(&self.backdrop);
        }
        let active = self.drag.as_ref().map(|d| d.control).or(self.hover);
        let count = self.chips_playing();
        let shared = &self.shared;
        let value = |param: usize| shared.value(param);
        let patch = self.panel.current_patch(shared.patch(), &value);
        let notice = self.holds_tune_data();
        let mut canvas = Canvas::new(&mut self.scratch, pw, ph, scale);
        let program = shared.program();
        // A reloaded project's sound from a tune is in no list: its saved label names it.
        let label = if self.tune.is_none() { shared.label() } else { String::new() };
        let kept = label.split_once('\n').filter(|(name, _)| !name.is_empty());
        let patch = if kept.is_some() { usize::MAX } else { patch };
        if let (Some((_, title)), false) = (kept, back) {
            self.panel.draw_tune(&mut canvas, title, true);
        }
        if back {
            let map = &self.panel.params.map;
            let model = self.preview.as_ref().map_or_else(|| (self.panel.params.display)(map.model, value(map.model)), |job| job.model().to_string());
            let inside = Inside {
                index: self.inside,
                count,
                model: &model,
                tune: self.preview.as_ref().map(|_| self.tune.as_deref().unwrap_or("A TUNE")),
                levels: self.preview.is_none() || self.preview_chip.1,
                chip: &self.chip,
                marks: &self.marks,
                flow: self.flow / FLOW_MS,
                over: self.over_chip,
                page: &self.page_build,
            };
            self.panel.draw_back(&mut canvas, &inside, self.frame.as_ref());
            self.panel.draw_foot(&mut canvas, &value, active, self.frame.as_ref(), self.key, patch, Some(self.base));
        } else {
            self.panel.draw_dynamic(&mut canvas, &value, active, self.frame.as_ref(), self.key, patch, Some(self.base), program.in_use().is_some());
            self.panel.draw_page(&mut canvas, self.over_page);
            if self.panel.page == crate::panel::GRAINS {
                let words = self.monitor.as_ref().map_or([0; crate::monitor::GRAIN_WORDS], |monitor| monitor.grains());
                self.panel.draw_grains(&mut canvas, &words, value(self.panel.params.map.grains.on) >= 0.5, self.drops_shown);
                self.panel.draw_capture(&mut canvas, self.over_capture);
                self.panel.draw_presets(&mut canvas, self.over_preset);
            }
            let can_play = self.panel.params.play_tune.is_some() && self.monitor.is_some() && self.tune.is_some() && shared.source().is_some();
            if let Some(title) = &self.tune {
                // Cut where the export's length is, if it is there.
                let exports = self.panel.params.export_tune.is_some() && shared.source().is_some_and(|source| source.path.is_some());
                let shown: String = title.chars().take(if exports { self.panel.title_room() } else { usize::MAX }).collect();
                self.panel.draw_tune(&mut canvas, &shown, !can_play);
            }
            if can_play {
                self.panel.draw_play(&mut canvas, self.preview.is_some(), self.over_play);
            }
            if program.held.is_some() {
                self.panel.draw_program(&mut canvas, program.on, self.over_program);
            }
            let source = shared.source();
            if self.panel.params.export_tune.is_some() && source.as_ref().is_some_and(|source| source.path.is_some()) {
                self.panel.draw_export(&mut canvas, self.export.is_some(), self.over_export);
                self.panel.draw_length(&mut canvas, crate::panel::EXPORT_MINUTES[self.export_length % crate::panel::EXPORT_MINUTES.len()], self.over_length);
            }
            if self.song.1 > 1 && self.tune.is_some() && source.is_some() {
                self.panel.draw_song(&mut canvas, self.reading_song.unwrap_or(self.song.0), self.over_song);
            }
            if notice {
                self.panel.draw_tune_notice(&mut canvas);
            }
        }
        if let Some((name, _)) = kept {
            self.panel.draw_patch_name(&mut canvas, name);
        }
        if self.over_logo {
            self.panel.draw_logo_mark(&mut canvas);
            self.panel.draw_message(&mut canvas, if back { "BACK TO THE CONTROLS" } else { "LOOK INSIDE THE CHIP" });
        } else if let (Some(message), None) = (&self.message, active) {
            self.panel.draw_message(&mut canvas, message);
        }

        if self.paging > 0 && self.page_from.len() == self.scratch.len() {
            grains_in(&mut self.scratch, &self.page_from, pw, 1.0 - self.paging as f32 / PAGE_MS as f32);
        }
        if self.turning > 0 {
            let flat = self.scratch.clone();
            turn(&mut self.scratch, &flat, pw, ph, turned);
        }
        target[..width * height].fill(BG);
        for (row, line) in self.scratch.chunks_exact(pw).enumerate() {
            let at = (top + row) * width + left;
            target[at..at + pw].copy_from_slice(line);
        }
        true
    }

    /// Which of the things that are no [Control](crate::panel::Control) the pointer is on.
    fn look_under(&mut self) {
        self.over_program = self.on_program_switch();
        self.over_export = self.on_export_button();
        self.over_song = self.on_song_arrow();
        self.over_play = self.on_play_button();
        self.over_page = self.on_page_button();
        self.over_capture = self.on_capture_button();
        self.over_preset = self.on_preset();
        self.over_length = self.on_length_button();
        self.over_logo = self.on_logo();
        self.over_chip = self.on_chooser();
    }

    /// The pointer moved to a position in device pixels. `fine` is the Shift key.
    pub fn pointer_moved(&mut self, x: f64, y: f64, fine: bool) {
        let previous = self.pointer;
        self.pointer = (x, y);
        self.pointer_in = true;
        self.look_under();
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

    /// Files were dropped on the panel. The first that holds a tune gives its instruments
    /// to the patch selector, as [Ui::drop_tune] does. Returns whether the editor can take
    /// files at all. Reads files and runs the tune's code for a moment: never call it on
    /// an audio thread.
    pub fn drop_files(&mut self, paths: &[std::path::PathBuf]) -> bool {
        if self.panel.params.load_tune.is_none() {
            return false;
        }
        let mut failure = "NO FILE".to_string();
        for path in paths {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            let bytes = std::fs::metadata(path)
                .map_err(|error| error.to_string())
                .and_then(|file| if file.len() > MAX_TUNE_BYTES { Err("FILE TOO LARGE".to_string()) } else { Ok(()) })
                .and_then(|()| std::fs::read(path).map_err(|error| error.to_string()));
            // Sidplayer music with a `.str` file of its name beside it is one tune of six voices.
            let bytes = bytes.map(|bytes| {
                let second = self.panel.params.join_tune.filter(|_| name.to_ascii_lowercase().ends_with(".mus")).and_then(|join| {
                    ["str", "STR", "Str"].iter().find_map(|extension| {
                        let beside = path.with_extension(extension);
                        let small = std::fs::metadata(&beside).is_ok_and(|file| file.len() <= MAX_TUNE_BYTES);
                        small.then(|| std::fs::read(&beside).ok()).flatten().and_then(|second| join(&bytes, &second))
                    })
                });
                second.unwrap_or(bytes)
            });
            match bytes.and_then(|bytes| self.take_tune(&name, &bytes, Some(path))) {
                Ok(()) => return true,
                Err(error) => failure = error,
            }
        }
        self.say(failure);
        true
    }

    /// The bytes of a dropped file, for a caller that has no file system (a web page).
    /// A tune's instruments go to the patch selector, after the factory patches and in
    /// place of an earlier tune's, and the first of them is loaded, once [Ui::tick] has
    /// read the tune through; anything else leaves a message in the footer. Returns
    /// whether the editor can take tunes at all.
    pub fn drop_tune(&mut self, name: &str, bytes: &[u8]) -> bool {
        if self.panel.params.load_tune.is_none() {
            return false;
        }
        if let Err(error) = self.take_tune(name, bytes, None) {
            self.say(error);
        }
        true
    }

    /// Whether anything a project could save is derived from a tune: instruments in the
    /// list, or a sound from one. A tune that gave no instruments is not enough, but the
    /// sound of a reopened project stays loaded under it, and its label says so.
    pub fn holds_tune_data(&self) -> bool {
        self.panel.params.patches.len() > self.factory || self.shared.program().held.is_some() || !self.shared.label().is_empty()
    }

    /// Takes a dropped tune's or bank's instruments out of the patch list again, and the
    /// program with them: the editor is as it was before the drop, on the first factory
    /// patch if one of the instruments was loaded. Returns whether there was anything to
    /// take out. What a saved project already holds is the host's.
    pub fn forget_tune(&mut self) -> bool {
        let reading = self.job.take().is_some();
        if self.tune.is_none() && self.panel.params.patches.len() <= self.factory {
            if reading {
                self.say("NOT READ".to_string());
            }
            return reading;
        }
        let loaded = self.shared.patch() >= self.factory;
        self.panel.params.patches.truncate(self.factory);
        self.tune = None;
        self.export = None;
        self.stop_preview();
        self.song = (0, 1);
        self.reading_song = None;
        self.song_wait = 0;
        self.shared.clear_tune();
        if loaded && self.factory > 0 {
            // A factory patch has no program, so this ends the program too.
            self.select_patch(0);
        } else {
            self.shared.set_program(crate::ProgramChoice::default());
            self.shared.push(Gesture::Program(None));
        }
        self.say("TUNE REMOVED".to_string());
        true
    }

    /// Starts reading a tune; [Ui::tick] carries on with it. A tune still being read is
    /// dropped for the new one.
    fn take_tune(&mut self, name: &str, bytes: &[u8], path: Option<&std::path::Path>) -> Result<(), String> {
        let load = self.panel.params.load_tune.ok_or("CANNOT LOAD TUNES")?;
        if bytes.len() as u64 > MAX_TUNE_BYTES {
            return Err("FILE TOO LARGE".to_string());
        }
        let name: String = name.chars().take(MESSAGE_CHARS).collect();
        // Only a tune has subsongs and can be exported, not a patch bank.
        // Sidplayer music has no signature in the file: its name says it.
        let is_tune = bytes.starts_with(b"PSID") || bytes.starts_with(b"RSID") || name.to_ascii_lowercase().ends_with(".mus");
        let source = is_tune.then(|| Arc::new(crate::TuneFile { path: path.map(std::path::Path::to_path_buf), bytes: bytes.to_vec() }));
        // The subsong the file names, not the first: a game's first is often a sound effect
        // (user, 2026-12-28, a file of 23 whose music is the 16th).
        let job = attempt(|| load(bytes, crate::START_SONG)).and_then(|started| started)?;
        self.job = Some((name.clone(), job, source));
        self.reading_song = None;
        self.song_wait = 0;
        self.stop_preview();
        self.say(format!("0% READING {name}"));
        Ok(())
    }

    /// Shows a line in the footer. Cut to what fits beside the patch name.
    fn say(&mut self, text: String) {
        self.message = Some(text.chars().take(MESSAGE_CHARS).collect());
        self.revision += 1;
    }

    pub fn pointer_left(&mut self) {
        self.pointer_in = false;
        self.over_program = false;
        self.over_export = false;
        self.over_song = None;
        self.over_play = false;
        self.over_page = false;
        self.over_capture = false;
        self.over_preset = None;
        self.over_length = false;
        self.over_logo = false;
        self.over_chip = None;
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
        self.stop_preview();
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
        // Left and right step through the patches, as the arrows beside the patch's name do;
        // held, they go on stepping.
        if plain && matches!(code, Code::ArrowLeft | Code::ArrowRight) {
            if down {
                self.step_patch(if code == Code::ArrowLeft { -1 } else { 1 });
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
        mix(self.revision);
        let program = self.shared.program();
        mix(program.held.map_or(0, |bytes| bytes.iter().fold(1u64, |sum, byte| sum.wrapping_mul(31).wrapping_add(*byte as u64))));
        mix(program.on as u64 | (self.over_program as u64) << 1 | (self.over_export as u64) << 2 | (self.can_export() as u64) << 3 | (self.export.is_some() as u64) << 4);
        mix(self.reading_song.map_or(u64::MAX, u64::from));
        mix(self.shared.label().bytes().fold(7u64, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte as u64)));
        mix((self.song.0 as u64) << 32 | (self.song.1 as u64) << 2 | self.over_song.map_or(0, |step| if step < 0 { 1 } else { 2 }));
        mix(self.can_step_song() as u64 | (self.can_play() as u64) << 1 | (self.over_play as u64) << 2 | (self.preview.is_some() as u64) << 3 | (self.over_length as u64) << 4 | (self.export_length as u64) << 5);
        mix(self.panel.page as u64 | (self.over_page as u64) << 8 | (self.over_capture as u64) << 9 | (self.paging as u64) << 16 | self.over_preset.map_or(0, |preset| preset as u64 + 1) << 32);
        mix(self.drops_shown as u64);
        // The grains' picture moves while they sound.
        if self.panel.page == crate::panel::GRAINS {
            if let Some(monitor) = &self.monitor {
                monitor.grains().iter().for_each(|word| mix(*word));
            }
        }
        mix(self.back as u64 | (self.over_logo as u64) << 1 | (self.inside as u64) << 2 | self.over_chip.map_or(0, |chip| chip as u64 + 1) << 4 | (self.turning as u64) << 8);
        if self.back || self.turning > 0 {
            for byte in self.chip.registers.iter().chain(&self.chip.envelopes) {
                mix(*byte as u64);
            }
            mix(self.marks.iter().fold(0, |sum, mark| sum << 1 | (*mark > 0) as u64));
            mix((self.flow / FLOW_MS) as u64);
        }
        if let Some(frame) = &self.frame {
            for (low, high) in frame.scope {
                mix((low as u8 as u64) << 8 | high as u8 as u64);
            }
            mix(u32::from_le_bytes([frame.envelopes[0], frame.envelopes[1], frame.envelopes[2], 0]) as u64);
            for note in frame.notes {
                mix(note as u64);
            }
        }
        digest
    }

    /// Whether the pointer is on the program switch, which is there only while the sound
    /// in hand has a program.
    fn on_program_switch(&self) -> bool {
        self.shared.program().held.is_some() && self.front().is_some_and(|(x, y)| self.panel.program_hit(x, y))
    }

    fn hit(&self) -> Option<usize> {
        let (x, y) = self.logical().filter(|_| self.turning == 0)?;
        if self.back {
            self.panel.back_hit(x, y)
        } else {
            self.panel.hit(x, y)
        }
    }

    /// The pointer position in the panel's logical pixels, if it is over the panel.
    fn logical(&self) -> Option<(i32, i32)> {
        let scale = scale(self.width, self.height);
        let (pw, ph, left, top) = placement(self.width, self.height);
        let (x, y) = ((self.pointer.0 as i32).saturating_sub(left as i32), (self.pointer.1 as i32).saturating_sub(top as i32));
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
        self.select_patch((shown as i64 + step as i64).rem_euclid(count as i64) as usize);
    }

    /// Loads patch `next` of the selector's list, as one group of edits.
    fn select_patch(&self, next: usize) {
        if next >= self.panel.params.patches.len() {
            return;
        }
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
        // After the values, so the host has them when the program arrives; inside the
        // group, so it is part of the same action.
        let program = self.panel.params.patches[next].program;
        // What the project saves with a tune's sound: its name and the tune's title.
        let label = match &self.tune {
            // Printable ASCII and short enough for the state, as `sid_params::program::label`.
            Some(title) if next >= self.factory => {
                let clean = |text: &str, most: usize| -> String { text.chars().take(most).map(|c| if (' '..='~').contains(&c) { c } else { '?' }).collect() };
                format!("{}\n{}", clean(&self.panel.params.patches[next].name, 24), clean(title, 32))
            }
            _ => String::new(),
        };
        self.shared.kept.set_label(&label);
        let choice = crate::ProgramChoice { held: program, on: program.is_some() && self.program_wanted };
        self.shared.set_program(choice);
        self.shared.push(Gesture::Program(choice.in_use()));
        if grouped {
            self.shared.push(Gesture::GroupEnd);
        }
        // Another sound: with grains on, its note is captured.
        if self.shared.value(self.panel.params.map.grains.on) >= 0.5 {
            self.shared.push(Gesture::Capture);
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
        if self.message.take().is_some() {
            self.revision += 1;
        }
        self.end_drag();
        if self.turning > 0 {
            self.last_press = None;
            return;
        }
        if self.on_logo() {
            self.back = !self.back;
            self.turning = TURN_MS;
            self.look_at();
            self.hover = None;
            self.last_press = None;
            return;
        }
        if self.on_page_button() {
            // To the other page of the front. The backdrop is the page's: drawn anew.
            self.panel.page = if self.panel.page == crate::panel::GRAINS { crate::panel::FRONT } else { crate::panel::GRAINS };
            // The page that goes, as it was last drawn: the other one arrives over it in grains.
            self.page_from = self.scratch.clone();
            self.paging = PAGE_MS;
            self.backdrop = Vec::new();
            self.hover = None;
            self.revision += 1;
            self.last_press = None;
            return;
        }
        if let Some(preset) = self.on_preset() {
            // Its settings as one action. The note stays: these are the grains', not the sound's.
            let values = self.panel.params.grain_presets[preset].values.clone();
            self.shared.push(Gesture::GroupBegin);
            for (param, want) in values {
                self.click(param, want);
            }
            self.shared.push(Gesture::GroupEnd);
            self.revision += 1;
            self.last_press = None;
            return;
        }
        if self.on_capture_button() {
            self.shared.push(Gesture::Capture);
            self.last_press = None;
            return;
        }
        if let Some(chip) = self.on_chooser() {
            self.inside = chip;
            self.look_at();
            self.last_press = None;
            return;
        }
        if self.on_program_switch() {
            // Between the patch's program and its knobs alone. The program stays in hand.
            let mut choice = self.shared.program();
            choice.on = !choice.on;
            self.program_wanted = choice.on;
            self.shared.set_program(choice);
            self.shared.push(Gesture::Program(choice.in_use()));
            self.last_press = None;
            return;
        }
        if self.on_export_button() {
            self.start_export();
            self.last_press = None;
            return;
        }
        if let Some(step) = self.on_song_arrow() {
            self.step_song(step);
            self.last_press = None;
            return;
        }
        if self.on_length_button() {
            if self.export.is_none() {
                self.export_length = (self.export_length + 1) % crate::panel::EXPORT_MINUTES.len();
                self.say(format!("EXPORT TAKES {} MIN", crate::panel::EXPORT_MINUTES[self.export_length]));
            }
            self.last_press = None;
            return;
        }
        if self.on_play_button() {
            if self.preview.is_some() {
                self.stop_preview();
            } else {
                self.start_preview(self.reading_song.unwrap_or(self.song.0));
            }
            self.last_press = None;
            return;
        }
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
            Kind::Toggle if current < 0.5 && self.panel.would_silence(control.param, &|index| self.shared.value(index)) => self.say("ONE VOICE HAS TO PLAY".to_string()),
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
        self.stop_preview();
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
