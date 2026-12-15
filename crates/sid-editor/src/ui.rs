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
    /// The pointer is on the play button.
    over_play: bool,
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
            export_length: 0,
            over_length: false,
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
            let progress = job.step();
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
        let written = job.finish().and_then(|bytes| write_export(&name, &bytes));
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
        match export(&source.bytes, self.song.0, minutes as f64 * 60.0) {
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
        self.can_play() && self.logical().is_some_and(|(x, y)| self.panel.play_hit(x, y))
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
        match play(&source.bytes, song, monitor.sample_rate()) {
            Ok(job) => {
                monitor.preview_start();
                self.preview = Some(job);
                self.revision += 1;
                self.feed_preview();
            }
            Err(error) => self.say(error),
        }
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
        let (Some(job), Some(monitor)) = (self.preview.as_mut(), &self.monitor) else {
            return;
        };
        let ahead = (monitor.sample_rate() as usize / 4).min(crate::monitor::PREVIEW_RING / 2);
        let waiting = monitor.preview_waiting();
        if waiting >= ahead {
            return;
        }
        self.preview_block.clear();
        self.preview_block.resize(ahead - waiting, 0.0);
        match job.render(&mut self.preview_block) {
            Ok(()) => {
                // Under the instrument's own level, which plays on top of it.
                for sample in &mut self.preview_block {
                    *sample *= 0.7;
                }
                monitor.preview_push(&self.preview_block);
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
        let (x, y) = self.logical()?;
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
        match load(&source.bytes, song) {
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
        self.can_export() && self.logical().is_some_and(|(x, y)| self.panel.length_hit(x, y))
    }

    fn on_export_button(&self) -> bool {
        self.can_export() && self.logical().is_some_and(|(x, y)| self.panel.export_hit(x, y))
    }

    /// A slice of reading a dropped tune, if one is being read. The footer says how far
    /// it has come; at the end the tune's instruments are in the patch list.
    fn read_tune(&mut self) {
        let Some((name, job, _)) = self.job.as_mut() else {
            return;
        };
        let progress = job.step();
        if progress < 1.0 {
            let text = format!("{}% READING {name}", (progress.max(0.0) * 100.0) as u32);
            self.say(text);
            return;
        }
        let Some((name, job, source)) = self.job.take() else {
            return;
        };
        self.reading_song = None;
        match job.finish() {
            Ok(tune) if tune.patches.is_empty() => self.say("NO INSTRUMENT FOUND".to_string()),
            Ok(tune) => {
                let count = tune.patches.len();
                let title: String = if tune.title.trim().is_empty() { name } else { tune.title }.chars().take(32).collect();
                self.panel.params.patches.truncate(self.factory);
                self.panel.params.patches.extend(tune.patches.iter().cloned());
                // Before the patch is chosen: its label holds the title.
                self.tune = Some(title.clone());
                self.select_patch(self.factory);
                self.say(format!("{count} FROM {title}"));
                self.song = (tune.song, tune.songs.max(1));
                self.shared.set_tune(crate::Tune { title, patches: tune.patches, songs: tune.songs, song: tune.song });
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
        let mut canvas = Canvas::new(&mut self.scratch, pw, ph, scale);
        let program = shared.program();
        // A reloaded project's sound from a tune is in no list: its saved label names it.
        let label = if self.tune.is_none() { shared.label() } else { String::new() };
        let kept = label.split_once('\n').filter(|(name, _)| !name.is_empty());
        let patch = if kept.is_some() { usize::MAX } else { patch };
        if let Some((name, title)) = kept {
            self.panel.draw_patch_name(&mut canvas, name);
            self.panel.draw_tune(&mut canvas, title, true);
        }
        self.panel.draw_dynamic(&mut canvas, &value, active, self.frame.as_ref(), self.key, patch, Some(self.base), program.in_use().is_some());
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
        if self.tune.is_some() || program.held.is_some() || kept.is_some() {
            self.panel.draw_tune_notice(&mut canvas);
        }
        if let (Some(message), None) = (&self.message, active) {
            self.panel.draw_message(&mut canvas, message);
        }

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
        self.over_program = self.on_program_switch();
        self.over_export = self.on_export_button();
        self.over_song = self.on_song_arrow();
        self.over_play = self.on_play_button();
        self.over_length = self.on_length_button();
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
        let is_tune = bytes.starts_with(b"PSID") || bytes.starts_with(b"RSID");
        let source = is_tune.then(|| Arc::new(crate::TuneFile { path: path.map(std::path::Path::to_path_buf), bytes: bytes.to_vec() }));
        self.job = Some((name.clone(), load(bytes, 0)?, source));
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
        self.over_program = false;
        self.over_export = false;
        self.over_song = None;
        self.over_play = false;
        self.over_length = false;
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
        self.shared.program().held.is_some() && self.logical().is_some_and(|(x, y)| self.panel.program_hit(x, y))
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
