//! A tune as a package for a DAW: its notes as a MIDI file, its instruments as a patch
//! bank, a description of how the two belong together, and optionally the tune's own
//! sound to compare with. The plan is agent_docs/plan-song-export.md.
//!
//! The notes, the instruments and the MIDI bytes come from `sid-player`; this module
//! names the files, describes them and packs them. Nothing here touches a file: the
//! caller gets bytes.
//!
//! Everything in a package is derived from the tune. Never write one into the repository
//! and never bundle one. The package says so itself (README.txt and mapping.json).
//!
//! Not for the audio thread: it runs the tune's 6502 code and allocates.

use sid_instrument::ChipModel;
use sid_player::extract::Extractor;
use sid_player::midi::{self, Layout};
use sid_player::song::{Song, SongNote};
use sid_player::stream::TuneStream;

use crate::ableton::{self, SetTrack};
use crate::params;
use crate::reaper::{self, AudioTrack, ProjectTrack};
use crate::tune::{at_frame_rate, bank_of, calls_in, on_pal, program_of, to_knobs, MAX_BANK_PATCHES};
use crate::zip::{self, ZipError};

/// The number in mapping.json's "format". Raise it when a field changes meaning; adding
/// a field does not need it.
pub const MAPPING_FORMAT: u32 = 1;
/// The shortest and longest stretch of a tune an export takes, in seconds.
pub const MIN_SECONDS: f64 = 1.0;
pub const MAX_SECONDS: f64 = 1800.0;
/// Sample rate of the reference audio.
pub const REFERENCE_RATE: u32 = 44_100;

pub const NOTICE: &str = "Everything in this package is derived from the tune it was made from. The rights to the tune stay with its original rights holders, and sharing this package or a project made with it may need their permission.";

/// Tune frames played by one [Export::step], as [crate::tune::Extraction] does it.
const FRAMES_PER_STEP: u32 = 30;
/// Reference audio rendered by one step: a fifth of a second.
const SAMPLES_PER_STEP: usize = REFERENCE_RATE as usize / 5;

/// A text field of the file's header, in printable ASCII; anything else becomes `?`.
fn header_text(bytes: &[u8], at: usize) -> String {
    let field = bytes.get(at..at + 32).unwrap_or(&[]);
    let text: String = field.iter().take_while(|byte| **byte != 0).map(|byte| if (0x20..0x7F).contains(byte) { *byte as char } else { '?' }).collect();
    text.trim().to_string()
}

/// What the file's header says about itself.
#[derive(Clone, Debug)]
pub struct Source {
    pub title: String,
    pub author: String,
    pub released: String,
    /// "PSID", "RSID" or "MUS" (Sidplayer music).
    pub kind: &'static str,
    pub songs: u32,
    /// The subsong exported, 0 for the first.
    pub subsong: u32,
    pub file_bytes: usize,
    /// The chip the header asks for; 6581 if it does not say.
    pub model: ChipModel,
    /// The machine the header names, which the tune is run on. The package is for the
    /// plugin's chip, a PAL one, whatever this is ([crate::tune::on_pal]).
    pub video: sid_player::Video,
    /// How many chips the file is written for. The song has the notes of all of them, a
    /// track for each chip and instrument.
    pub sids: u32,
}

impl Source {
    /// One frame of the tune's machine, in cycles of the plugin's chip.
    fn frame(&self) -> f64 {
        self.video.frame_cycles() as f64 * sid_core::PAL_CLOCK_HZ as f64 / self.video.clock_hz() as f64
    }

    fn read(bytes: &[u8], subsong: u32) -> Result<Source, String> {
        // A SID file, or Sidplayer music, whose header is made up and has its text.
        let head = crate::tune::header(bytes).map_err(|error| if bytes.starts_with(b"PSID") || bytes.starts_with(b"RSID") || sid_player::mus_host::looks_like(bytes) { error } else { "not a .sid or .mus file".to_string() })?;
        let kind = if head.mus { "MUS" } else if head.rsid { "RSID" } else { "PSID" };
        let songs = head.songs;
        if subsong >= songs.max(1) {
            return Err(format!("the file has {songs} subsongs; {subsong} is not one of them (0 is the first)"));
        }
        if head.mus {
            return Ok(Source { title: head.name.clone(), author: head.author.clone(), released: head.released.clone(), kind, songs, subsong, file_bytes: bytes.len(), model: ChipModel::Mos6581, video: head.video, sids: head.sids });
        }
        // The 8580 only where the header names it alone; the 6581 for none and for either.
        let model = head.model.unwrap_or(ChipModel::Mos6581);
        Ok(Source { title: header_text(bytes, 0x16), author: header_text(bytes, 0x36), released: header_text(bytes, 0x56), kind, songs, subsong, file_bytes: bytes.len(), model, video: head.video, sids: head.sids })
    }
}

/// The reference audio while it is being rendered.
struct Reference {
    stream: TuneStream,
    samples: Vec<f32>,
    wanted: usize,
    /// Why the tune's code stopped early, if it did. The audio up to there is kept.
    stopped: Option<String>,
}

/// What an export holds besides the notes, the instruments and their description.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    /// The tune's own sound, to compare with: reference.wav.
    pub reference: bool,
    /// A REAPER project of the notes and instruments ([crate::reaper]): song.rpp.
    pub reaper: bool,
    /// The digitized sound the tune plays through the volume register, alone, if it
    /// plays any: samples.wav. No note or instrument holds that sound.
    pub samples: bool,
    /// An Ableton Live set of the notes and instruments ([crate::ableton]): song.als.
    pub ableton: bool,
    /// The notes as the plugin plays them, one instance per track as in the projects,
    /// mixed, to compare with the reference: replay.wav.
    pub replay: bool,
}

impl Extras {
    /// From bits: 1 the reference, 2 the REAPER project, 4 the samples, 8 the Live set,
    /// 16 the replay.
    pub fn from_bits(bits: u32) -> Extras {
        Extras { reference: bits & 1 != 0, reaper: bits & 2 != 0, samples: bits & 4 != 0, ableton: bits & 8 != 0, replay: bits & 16 != 0 }
    }
}

/// An export in progress, a slice at a time, for a caller that draws in between.
pub struct Export {
    /// Until the tune has been played through; then [Export::song] has what it found.
    extractor: Option<Extractor>,
    song: Option<Result<Song, String>>,
    source: Source,
    seconds: f64,
    reference: Option<Reference>,
    extras: Extras,
    /// The tune, kept to run it once more for its samples.
    tune: Vec<u8>,
    /// The search for sampled sound, while it runs, and what it found.
    sampling: Option<Sampling>,
    sampled: Option<SampledSound>,
}

/// The tune's sampled sound, found and rendered a slice at a time: first the tune is run
/// once more for its register writes, then those of the volume register are played
/// through the chip, if they are sample playback.
enum Sampling {
    Trace { tune: sid_player::Tune, writes: Vec<sid_core::trace::RegWrite>, until: u64 },
    Render { sound: SoundRender, frames: usize },
}

/// Register writes as sound, a slice at a time: the chip, then the C64's output path.
/// From cycle 0, so it lines up with the notes.
struct SoundRender {
    runner: sid_core::SidRunner,
    path: sid_core::analog::OutputPath,
    sound: Vec<f32>,
    wanted: usize,
}

impl SoundRender {
    fn new(model: ChipModel, writes: &[sid_core::trace::RegWrite], duration_cycles: u64, clock_hz: u32) -> SoundRender {
        let mut runner = sid_core::SidRunner::with_clock(model, REFERENCE_RATE, clock_hz);
        for write in writes {
            runner.enqueue(write.cycle, write.addr, write.val);
        }
        let wanted = (duration_cycles * REFERENCE_RATE as u64 / clock_hz.max(1) as u64) as usize;
        SoundRender { runner, path: sid_core::analog::OutputPath::c64(REFERENCE_RATE as f64), sound: Vec::with_capacity(wanted), wanted }
    }

    /// Renders a little more. Returns whether all of it is there.
    fn step(&mut self) -> bool {
        let have = self.sound.len();
        let count = SAMPLES_PER_STEP.min(self.wanted - have);
        self.sound.resize(have + count, 0.0);
        self.runner.process(&mut self.sound[have..]);
        self.path.process_buf(&mut self.sound[have..]);
        self.sound.len() >= self.wanted
    }
}

impl Export {
    /// Starts exporting the first `seconds` of `subsong` (0 is the first) of a `.sid`
    /// file, with the `extras` asked for.
    pub fn new(bytes: &[u8], subsong: u32, seconds: f64, extras: Extras) -> Result<Export, String> {
        if !(MIN_SECONDS..=MAX_SECONDS).contains(&seconds) {
            return Err(format!("the length must be {MIN_SECONDS} to {MAX_SECONDS} seconds"));
        }
        let source = Source::read(bytes, subsong)?;
        let extractor = Extractor::new(bytes, subsong, seconds, 0)?;
        let reference = match extras.reference {
            true => Some(Reference {
                stream: TuneStream::new(bytes, Some(subsong), source.model, REFERENCE_RATE)?,
                samples: Vec::new(),
                wanted: (seconds * REFERENCE_RATE as f64).round() as usize,
                stopped: None,
            }),
            false => None,
        };
        Ok(Export { extractor: Some(extractor), song: None, source, seconds, reference, extras, tune: if extras.samples { bytes.to_vec() } else { Vec::new() }, sampling: None, sampled: None })
    }

    /// Does a little more. Returns how far the export has come, 0 to 1; at 1
    /// [Export::finish] is due.
    pub fn step(&mut self) -> f32 {
        // The parts, each as long as the others for the progress: playing the tune
        // through, its own sound if asked for, its samples if asked for.
        let parts = 1.0 + self.reference.is_some() as u8 as f32 + self.extras.samples as u8 as f32;
        let progress = |part: f32, done: f32| ((part + done.clamp(0.0, 1.0)) / parts).min(0.999);
        if let Some(extractor) = &mut self.extractor {
            let done = extractor.step(FRAMES_PER_STEP);
            if done >= 1.0 {
                self.song = self.extractor.take().map(|extractor| extractor.finish_song());
                self.start_sampling();
            }
            return progress(0.0, done);
        }
        if let Some(reference) = &mut self.reference {
            let have = reference.samples.len();
            let count = SAMPLES_PER_STEP.min(reference.wanted - have);
            if count > 0 && reference.stopped.is_none() {
                reference.samples.resize(have + count, 0.0);
                let mut frames = Vec::new();
                if let Err(error) = reference.stream.render(&mut reference.samples[have..], &mut frames) {
                    reference.samples.truncate(have);
                    reference.stopped = Some(error);
                }
                if reference.stopped.is_none() && reference.samples.len() < reference.wanted {
                    return progress(1.0, reference.samples.len() as f32 / reference.wanted.max(1) as f32);
                }
            }
        }
        let before = parts - 1.0;
        match self.sampling.take() {
            Some(Sampling::Trace { mut tune, mut writes, mut until }) => {
                for _ in 0..FRAMES_PER_STEP {
                    if tune.machine_time() >= until {
                        break;
                    }
                    match tune.play_frame() {
                        Ok(frame) => writes.extend(frame),
                        // The extractor stops there too.
                        Err(_) => until = 0,
                    }
                }
                if tune.machine_time() < until {
                    let done = tune.machine_time() as f32 / until.max(1) as f32;
                    self.sampling = Some(Sampling::Trace { tune, writes, until });
                    return progress(before, done * 0.5);
                }
                let found = sid_player::recon::samples(&writes);
                let duration = self.song.as_ref().and_then(|song| song.as_ref().ok()).map_or(0, |song| song.duration_cycles);
                if found.frames == 0 {
                    self.sampled = Some(SampledSound { frames: 0, wav: None });
                    return 1.0;
                }
                self.sampling = Some(Sampling::Render { sound: SoundRender::new(self.source.model, &found.writes, duration, self.source.video.clock_hz()), frames: found.frames });
                progress(before, 0.5)
            }
            Some(Sampling::Render { mut sound, frames }) => {
                if sound.step() {
                    self.sampled = Some(SampledSound { frames, wav: Some(wav(&sound.sound)) });
                    return 1.0;
                }
                let done = sound.sound.len() as f32 / sound.wanted.max(1) as f32;
                self.sampling = Some(Sampling::Render { sound, frames });
                progress(before, 0.5 + done * 0.5)
            }
            None => 1.0,
        }
    }

    /// With samples asked for and notes found: sets up running the tune once more.
    fn start_sampling(&mut self) {
        if !self.extras.samples {
            return;
        }
        let Some(Ok(song)) = &self.song else {
            return;
        };
        // The song here is still in the cycles of the tune's own machine.
        match sid_player::Tune::load_as(&self.tune, self.source.subsong, self.source.video) {
            Ok(tune) => self.sampling = Some(Sampling::Trace { tune, writes: Vec::new(), until: song.duration_cycles }),
            Err(_) => self.sampled = Some(SampledSound { frames: 0, wav: None }),
        }
    }

    /// The package. Call when [Export::step] has returned 1; earlier, it holds what was
    /// played so far, and samples asked for are then looked for in one go.
    pub fn finish(self) -> Result<Package, String> {
        let song = match (self.song, self.extractor) {
            (Some(song), _) => song,
            (None, Some(extractor)) => extractor.finish_song(),
            (None, None) => Err("nothing was played".to_string()),
        };
        let song = song.map_err(|error| format!("no notes found in the first {} s: {error}", self.seconds))?;
        if song.notes.is_empty() || song.patches.is_empty() {
            return Err(format!("no notes found in the first {} s", self.seconds));
        }
        let reference = self.reference.map(|reference| (wav(&reference.samples), reference.stopped));
        let samples = match (self.extras.samples, self.sampled) {
            (true, Some(sampled)) => Some(sampled),
            (true, None) => Some(samples(&self.tune, &self.source, song.duration_cycles)),
            (false, _) => None,
        };
        // From here on for the plugin's chip; the tune's own cycles were needed until now.
        let song = on_pal(song);
        Ok(package(&song, &self.source, reference, samples, self.extras.reaper, self.extras.ableton, self.extras.replay))
    }
}

/// [Export] in one call.
pub fn export(bytes: &[u8], subsong: u32, seconds: f64, extras: Extras) -> Result<Package, String> {
    let mut export = Export::new(bytes, subsong, seconds, extras)?;
    while export.step() < 1.0 {}
    export.finish()
}

/// The sampled sound of a tune's first `duration_cycles`, if it plays any.
struct SampledSound {
    /// PAL frames in which samples are played; 0 if there are none.
    frames: usize,
    /// The file and the gain it was scaled by, if there is sound.
    wav: Option<(Vec<u8>, f32)>,
}

fn samples(tune: &[u8], source: &Source, duration_cycles: u64) -> SampledSound {
    let found = sid_player::recon::original(tune, source.subsong, duration_cycles).map(|writes| sid_player::recon::samples(&writes));
    match found {
        Ok(found) if found.frames > 0 => SampledSound { frames: found.frames, wav: Some(wav(&sampled_sound(source.model, &found.writes, duration_cycles, source.video.clock_hz()))) },
        _ => SampledSound { frames: 0, wav: None },
    }
}

/// Volume-register writes as sound: the chip, then the C64's output path, as the
/// reference is rendered. From cycle 0, so it lines up with the notes.
fn sampled_sound(model: ChipModel, writes: &[sid_core::trace::RegWrite], duration_cycles: u64, clock_hz: u32) -> Vec<f32> {
    let mut sound = sid_core::trace::render_clocked(model, writes, duration_cycles, REFERENCE_RATE, false, clock_hz);
    sid_core::analog::OutputPath::c64(REFERENCE_RATE as f64).process_buf(&mut sound);
    sound
}

/// One note track of the MIDI file.
#[derive(Clone, Debug)]
pub struct Track {
    pub name: String,
    /// Notes in the track.
    pub notes: usize,
}

/// The files of an export and what to tell the user about it.
pub struct Package {
    /// Name and content, in archive order.
    pub files: Vec<(&'static str, Vec<u8>)>,
    pub tracks: Vec<Track>,
    pub patches: usize,
    /// Notes found, including those not in the MIDI file.
    pub notes: usize,
    /// Notes left out of the MIDI file: no pitch MIDI can name.
    pub left_out: usize,
    /// Notes with no instrument, on the track named `unclassified`.
    pub unclassified: usize,
    pub seconds: f64,
    /// The reference audio was scaled down by this factor to fit; 1 if not.
    pub reference_gain: f32,
    /// Why the reference audio is shorter than asked for, if it is.
    pub reference_stopped: Option<String>,
    /// PAL frames in which the tune plays samples: None if not asked for, 0 if it plays
    /// none (and the package has no samples.wav).
    pub sample_frames: Option<usize>,
    /// Notes a second on a chip, if there are more than a tune played with notes and
    /// instruments has (`Song::too_many_notes`): the export then says little about the tune.
    pub too_many_notes: Option<f64>,
}

/// What an export says of a tune with that many notes a second.
pub fn too_many_notes_text(rate: f64) -> String {
    format!("About {rate:.0} notes a second on a chip: this tune is not played with notes and instruments (it plays sampled sound, or writes patterns straight to the registers), so the notes and instruments here say little about it.")
}

impl Package {
    /// The package as one uncompressed ZIP archive.
    pub fn zip(&self) -> Result<Vec<u8>, ZipError> {
        let files: Vec<(&str, &[u8])> = self.files.iter().map(|(name, content)| (*name, content.as_slice())).collect();
        zip::stored(&files)
    }
}

/// Mono 16-bit PCM. Scaled down as a whole if it would clip: the chip's filter can pass
/// full scale, and clipping is not the chip. Returns the bytes and the gain used.
fn wav(samples: &[f32]) -> (Vec<u8>, f32) {
    let peak = samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let gain = if peak > 1.0 { 1.0 / peak } else { 1.0 };
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&REFERENCE_RATE.to_le_bytes());
    out.extend_from_slice(&(REFERENCE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&(((sample * gain).clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    (out, gain)
}

/// A JSON string. The input is ASCII by construction; anything else is escaped anyway.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' | '\\' => {
                out.push('\\');
                out.push(character);
            }
            ' '..='~' => out.push(character),
            other => {
                let mut units = [0u16; 2];
                for unit in other.encode_utf16(&mut units) {
                    out.push('\\');
                    out.push_str(&format!("u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
    out
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.join(", "))
}

fn model_name(model: ChipModel) -> &'static str {
    match model {
        ChipModel::Mos8580 => "8580",
        _ => "6581",
    }
}

/// What a file says about itself when it is passed on without the rest of the package.
fn label(source: &Source) -> String {
    let title = if source.title.is_empty() { "a tune without a title" } else { source.title.as_str() };
    let mut text = format!("Derived from the tune: {title}");
    for (what, value) in [("by", &source.author), ("released", &source.released)] {
        if !value.is_empty() {
            text.push_str(&format!(", {what}: {value}"));
        }
    }
    text.push_str(". The rights to the tune stay with its original rights holders.");
    text
}

/// The MIDI file with `text` as its copyright notice, which the standard wants as the
/// first event of the first track. A file that does not start as the writer's do is left
/// as it is.
fn with_copyright(mut midi: Vec<u8>, text: &str) -> Vec<u8> {
    const TRACK: usize = 14;
    const BODY: usize = TRACK + 8;
    if midi.get(TRACK..TRACK + 4) != Some(b"MTrk".as_slice()) || midi.len() < BODY {
        return midi;
    }
    let text = &text.as_bytes()[..text.len().min(0x3FFF)];
    // No time passed, the event, and its length in two groups of seven bits.
    let mut event = vec![0x00, 0xFF, 0x02, (text.len() >> 7) as u8 | 0x80, (text.len() & 0x7F) as u8];
    event.extend_from_slice(text);
    let length = u32::from_be_bytes([midi[TRACK + 4], midi[TRACK + 5], midi[TRACK + 6], midi[TRACK + 7]]) + event.len() as u32;
    midi[TRACK + 4..BODY].copy_from_slice(&length.to_be_bytes());
    midi.splice(BODY..BODY, event);
    midi
}

/// The bank, version 1 of the format (`undead-sid`'s docs/sidpatch.md): the song's
/// instruments in the order of the MIDI file's tracks (of a song for several chips, of all
/// its chips: mapping.json has each track's), a patch a line. The song is on PAL, so the
/// bank is, with the tune's call rate for the plugin to play the programs at its speed.
fn bank(song: &Song, source: &Source) -> String {
    let text = |field: &str| Some(field.trim().to_string()).filter(|field| !field.is_empty());
    let made = sid_player::bank::Bank {
        model: Some(if source.model == ChipModel::Mos8580 { sid_player::bank::Model::Mos8580 } else { sid_player::bank::Model::Mos6581 }),
        notice: Some(label(source)),
        title: text(&source.title),
        author: text(&source.author),
        released: text(&source.released),
        subsong: u16::try_from(source.subsong + 1).ok().filter(|&number| number <= 256),
        seconds: Some((song.duration_cycles as f64 / song.clock_hz.max(1) as f64).round().clamp(0.0, 86400.0) as u32),
        tool: Some(format!("UndeadSID {}", env!("CARGO_PKG_VERSION"))),
        ..bank_of(song)
    };
    // Every slot has a patch, an id and a name, so this is never the error's text.
    made.to_json().unwrap_or_else(|why| format!("{{\"sidpatch\": 1, \"notice\": {}, \"patches\": []}}\n", quoted(&why)))
}

/// Whether the MIDI file lets the note before `note` run on into it. One that starts a
/// program of its own is an ordinary note there, which Legato does not tie.
fn overlaps(note: &SongNote) -> bool {
    note.tied && !note.restarts
}

/// Whether the notes a chip plays with instrument `index`, which are one track, can be
/// played with the plugin's legato on: some are tied, and no two sound together
/// otherwise. Legato ties a note to the one note held, so a track that also plays chords
/// would lose them to it.
fn legato_track(song: &Song, chip: u8, index: usize) -> bool {
    let mut notes: Vec<_> = song.notes.iter().filter(|note| note.root.is_some() && note.chip == chip && note.patch == Some(index)).collect();
    notes.sort_by_key(|note| note.start_cycle);
    notes.iter().any(|note| overlaps(note)) && notes.windows(2).all(|pair| pair[1].tied || pair[1].start_cycle >= pair[0].end_cycle)
}

/// What a project holds for each track of the MIDI file: the track's name, the plugin's
/// parameter values and its saved state. The plugin has the track's instrument, its
/// program on, on the tune's chip.
/// What the plugin of track `index` of the MIDI file is set to: its knobs and its register
/// program. The track's instrument and chip are the MIDI writer's own account
/// (`MidiFile::patches`, `chips`): in a song for several chips track N is not instrument N.
/// The version 1 patch beside instrument `index`, if the song has one for each.
fn more_of(song: &Song, index: usize) -> Option<&sid_player::bank::Patch> {
    song.programs.get(index).filter(|_| song.programs.len() == song.patches.len())
}

fn track_sound(song: &Song, model: i32, midi: &midi::MidiFile, index: usize) -> ([i32; params::COUNT], Option<sid_instrument::Program>) {
    let patch = midi.patches.get(index).copied().flatten();
    let chip = midi.chips.get(index).copied().unwrap_or(0);
    // No instrument: the notes with none, on the default sound.
    let (mut plain, program) = match patch.and_then(|index| Some((index, song.patches.get(index)?))) {
        Some((index, patch)) => (to_knobs(&at_frame_rate(patch, song.frame_cycles)).plain, Some(program_of(patch, more_of(song, index), song.frame_cycles).0)),
        None => (params::default_plain(), None),
    };
    if let Some(at) = params::index_of(params::MODEL) {
        plain[at] = model;
    }
    if let Some(at) = params::index_of(params::LEGATO) {
        plain[at] = patch.is_some_and(|patch| patch < song.patches.len() && legato_track(song, chip, patch)) as i32;
    }
    // The notes are timed where the tune raised the gate, and the tune's own sound was as
    // late as the chip makes it. Starting them on time puts them ahead of it: 30 ms in
    // `clean_room.sid`.
    if let Some(at) = params::index_of(params::TIGHT) {
        plain[at] = 0;
    }
    (plain, program)
}

/// The MIDI file as the plugin plays it: one instance per track, set as in the projects,
/// each given its track's notes, all mixed as a DAW's master does. In one go: about as
/// long as the tracks are many.
fn replay(song: &Song, source: &Source, midi: &midi::MidiFile) -> Option<Vec<f32>> {
    let found = reaper::notes(&midi.bytes)?;
    let wanted = (song.duration_cycles * REFERENCE_RATE as u64 / song.clock_hz.max(1) as u64) as usize;
    let per_tick = found.micros_per_quarter as f64 / found.ticks_per_quarter as f64 / 1e6 * REFERENCE_RATE as f64;
    let model = (source.model == ChipModel::Mos8580) as i32;
    let mut mix = vec![0.0f32; wanted];
    let mut one = vec![0.0f32; wanted];
    for (index, events) in found.tracks.iter().skip(1).enumerate() {
        let (plain, program) = track_sound(song, model, midi, index);
        let mut player = crate::player::Player::new(REFERENCE_RATE);
        player.set_plain(&plain);
        player.set_program(program);
        let mut at = 0usize;
        for (tick, [status, key, velocity]) in events {
            let to = ((*tick as f64 * per_tick) as usize).clamp(at, wanted);
            player.render(&mut one[at..to]);
            at = to;
            match status & 0xF0 == 0x90 && *velocity > 0 {
                true => player.note(*key, true),
                false => player.note(*key, false),
            }
        }
        player.render(&mut one[at..]);
        for (sum, sample) in mix.iter_mut().zip(&one) {
            *sum += sample;
        }
    }
    Some(mix)
}

fn project_tracks(song: &Song, source: &Source, midi: &midi::MidiFile) -> Vec<(String, [i32; params::COUNT], Vec<u8>)> {
    let model = (source.model == ChipModel::Mos8580) as i32;
    midi.tracks
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let (plain, program) = track_sound(song, model, midi, index);
            (format!("{:02} {name}", index + 1), plain, reaper::plugin_state_labelled(&plain, program.as_ref(), &crate::program::label(name, &source.title)))
        })
        .collect()
}

/// The Ableton Live set of an export: tracks as in the REAPER project, without the
/// samples track.
fn ableton_set(song: &Song, source: &Source, midi: &midi::MidiFile, seconds: f64) -> Option<Vec<u8>> {
    let tracks: Vec<SetTrack> = project_tracks(song, source, midi).into_iter().map(|(name, plain, state)| SetTrack { name, state, plain }).collect();
    ableton::set(&midi.bytes, seconds, &tracks, &label(source))
}

/// The REAPER project of an export: every track of the MIDI file with its notes and its
/// plugin.
fn reaper_project(song: &Song, source: &Source, midi: &midi::MidiFile, seconds: f64, with_samples: bool) -> Option<String> {
    let tracks: Vec<ProjectTrack> = project_tracks(song, source, midi).into_iter().map(|(name, _, state)| ProjectTrack { name, state }).collect();
    let title = format!("UndeadSID export of: {}", if source.title.is_empty() { "(no title in the file)" } else { source.title.as_str() });
    let audio = [AudioTrack { name: "samples", file: "samples.wav", seconds }];
    reaper::project(&midi.bytes, seconds, &tracks, if with_samples { &audio } else { &[] }, &[&title, NOTICE, "A reconstruction to edit, not the tune. See README.txt in the export."])
}

fn package(song: &Song, source: &Source, reference: Option<((Vec<u8>, f32), Option<String>)>, samples: Option<SampledSound>, reaper: bool, ableton: bool, with_replay: bool) -> Package {
    let mut midi = midi::to_midi(song, Layout::ByPatch);
    midi.bytes = with_copyright(midi.bytes, &label(source));
    let seconds = song.duration_cycles as f64 / song.clock_hz.max(1) as f64;
    let unclassified = song.notes.iter().filter(|note| note.root.is_some() && note.patch.is_none_or(|index| index >= song.patches.len())).count();

    let mut tracks = Vec::new();
    let mut entries = Vec::new();
    for (index, name) in midi.tracks.iter().enumerate() {
        // Which instrument and chip the MIDI writer made the track for.
        let of = midi.patches.get(index).copied().flatten().filter(|of| *of < song.patches.len());
        let chip = midi.chips.get(index).copied().unwrap_or(0);
        let patch = of.and_then(|of| song.patches.get(of));
        // The notes the MIDI writer put in this track: those of its chip with a pitch and
        // this patch, or, for the track without one, those with a pitch and no patch.
        let notes: Vec<_> = song
            .notes
            .iter()
            .filter(|note| note.root.is_some() && note.chip == chip)
            .filter(|note| match of {
                Some(of) => note.patch == Some(of),
                None => note.patch.is_none_or(|of| of >= song.patches.len()),
            })
            .collect();
        // The channel is the instrument's, as the MIDI writer has it.
        let slot = of.unwrap_or(song.patches.len());
        tracks.push(Track { name: name.clone(), notes: notes.len() });
        let mut fields = vec![
            format!("\"track\": {}", index + 1),
            format!("\"channel\": {}", slot % 16 + 1),
            format!("\"name\": {}", quoted(name)),
            format!("\"chip\": {}", chip + 1),
            format!("\"bank_patch\": {}", of.map_or("null".to_string(), |of| (of + 1).to_string())),
            format!("\"notes\": {}", notes.len()),
        ];
        let voices: Vec<String> = (0..3u8).filter(|voice| notes.iter().any(|note| note.voice == *voice)).map(|voice| (voice + 1).to_string()).collect();
        fields.push(format!("\"voices\": {}", list(&voices)));
        if let (Some(low), Some(high)) = (notes.iter().filter_map(|note| note.root).min(), notes.iter().filter_map(|note| note.root).max()) {
            fields.push(format!("\"lowest_key\": {low}"));
            fields.push(format!("\"highest_key\": {high}"));
            // The MIDI file and the plugin play equal temperament: this is what is lost.
            let cents = notes.iter().map(|note| note.tuning_cents);
            fields.push(format!("\"tuning_cents\": [{}, {}]", cents.clone().min().unwrap_or(0), cents.max().unwrap_or(0)));
        }
        if let Some(patch) = patch {
            // As the bank has it.
            if let Some(more) = of.and_then(|of| more_of(song, of)) {
                fields.push(format!("\"patch\": {}", more.to_json(&(of.unwrap_or(0) + 1).to_string(), &patch.name)));
            }
            // Tied notes, and none that sound together: the plugin's Legato can play it.
            fields.push(format!("\"tied_notes\": {}", notes.iter().filter(|note| overlaps(note)).count()));
            fields.push(format!("\"legato\": {}", of.is_some_and(|of| legato_track(song, chip, of))));
            let lost = |items: Vec<String>| list(&items.iter().map(|item| quoted(item)).collect::<Vec<_>>());
            // As the plugin plays it: the program at the tune's own rate, the knobs once
            // a frame.
            fields.push(format!("\"not_in_the_program\": {}", lost(program_of(patch, of.and_then(|of| more_of(song, of)), song.frame_cycles).1)));
            fields.push(format!("\"not_in_the_knobs\": {}", lost(to_knobs(&at_frame_rate(patch, song.frame_cycles)).lost)));
        }
        entries.push(format!("    {{{}}}", fields.join(", ")));
    }

    let mut json = String::from("{\n");
    let mut line = |key: &str, value: String| json.push_str(&format!("  {}: {value},\n", quoted(key)));
    line("format", MAPPING_FORMAT.to_string());
    line("made_by", quoted(concat!("UndeadSID ", env!("CARGO_PKG_VERSION"))));
    line("notice", quoted(NOTICE));
    line(
        "source",
        format!(
            "{{\"title\": {}, \"author\": {}, \"released\": {}, \"kind\": {}, \"subsongs\": {}, \"subsong\": {}, \"file_bytes\": {}, \"chip\": {}, \"chips\": {}}}",
            quoted(&source.title),
            quoted(&source.author),
            quoted(&source.released),
            quoted(source.kind),
            source.songs,
            source.subsong + 1,
            source.file_bytes,
            quoted(model_name(source.model)),
            source.sids
        ),
    );
    // The plugin's chip, for which the bank and the frame below are; the tune's own machine beside it.
    line("clock_hz", song.clock_hz.to_string());
    line("tune_clock_hz", source.video.clock_hz().to_string());
    // Cycles between two calls of the tune's player: what one step of a patch in the
    // bank lasts. With PROGRAM on the plugin steps at that rate; its knobs step once a
    // frame, so for them a patch is re-timed when it is loaded.
    line("frame_cycles", song.frame_cycles.to_string());
    line("player_calls_per_frame", calls_in(source.frame(), song.frame_cycles).to_string());
    line("seconds", format!("{seconds:.3}"));
    line("midi", format!("{{\"file\": \"song.mid\", \"layout\": {}, \"ticks_per_second\": {}, \"velocity\": {}}}", quoted(if song.chips > 1 { "one track per chip and patch" } else { "one track per patch" }), midi::TICKS_PER_SECOND, midi::VELOCITY));
    line("bank", format!("{{\"file\": \"song.sidpatch\", \"patches\": {}}}", song.patches.len()));
    let sample_frames = samples.as_ref().map(|samples| samples.frames);
    let sampled = samples.and_then(|samples| samples.wav.map(|wav| (wav, samples.frames)));
    if let Some(((_, gain), frames)) = &sampled {
        line("samples", format!("{{\"file\": \"samples.wav\", \"sample_rate\": {REFERENCE_RATE}, \"chip\": {}, \"frames\": {frames}, \"gain\": {gain:.4}, \"what\": \"the volume register's sound alone\"}}", quoted(model_name(source.model))));
    }
    let project = if reaper { reaper_project(song, source, &midi, seconds, sampled.is_some()) } else { None };
    if project.is_some() {
        line("project", "{\"file\": \"song.rpp\", \"host\": \"REAPER\", \"program\": \"on\"}".to_string());
    }
    let live_set = if ableton { ableton_set(song, source, &midi, seconds) } else { None };
    if live_set.is_some() {
        line("live_set", "{\"file\": \"song.als\", \"host\": \"Ableton Live\", \"program\": \"on\", \"samples_track\": false}".to_string());
    }
    line("notes", song.notes.len().to_string());
    line("notes_left_out", midi.left_out.to_string());
    line("notes_without_patch", unclassified.to_string());
    let (mut reference_gain, mut reference_stopped) = (1.0, None);
    if let Some(((_, gain), stopped)) = &reference {
        (reference_gain, reference_stopped) = (*gain, stopped.clone());
        line(
            "reference",
            format!("{{\"file\": \"reference.wav\", \"sample_rate\": {REFERENCE_RATE}, \"chip\": {}, \"gain\": {gain:.4}, \"stopped\": {}}}", quoted(model_name(source.model)), stopped.as_deref().map_or("null".to_string(), quoted)),
        );
    }
    json.push_str(&format!("  \"tracks\": [\n{}\n  ]\n}}\n", entries.join(",\n")));

    let replayed = if with_replay { replay(song, source, &midi).map(|sound| wav(&sound)) } else { None };
    let readme = readme(song, source, &tracks, midi.left_out, unclassified, seconds, reference.is_some(), replayed.is_some(), project.is_some(), live_set.is_some(), sampled.as_ref().map(|(_, frames)| *frames));
    let mut files: Vec<(&'static str, Vec<u8>)> = vec![("README.txt", readme.into_bytes()), ("song.mid", midi.bytes), ("song.sidpatch", bank(song, source).into_bytes()), ("mapping.json", json.into_bytes())];
    if let Some(project) = project {
        files.push(("song.rpp", project.into_bytes()));
    }
    if let Some(live_set) = live_set {
        files.push(("song.als", live_set));
    }
    if let Some(((bytes, _), _)) = sampled {
        files.push(("samples.wav", bytes));
    }
    if let Some(((bytes, _), _)) = reference {
        files.push(("reference.wav", bytes));
    }
    if let Some((bytes, _)) = replayed {
        files.push(("replay.wav", bytes));
    }
    Package { files, tracks, patches: song.patches.len(), notes: song.notes.len(), left_out: midi.left_out, unclassified, seconds, reference_gain, reference_stopped, sample_frames, too_many_notes: song.too_many_notes() }
}

#[allow(clippy::too_many_arguments)]
fn readme(song: &Song, source: &Source, tracks: &[Track], left_out: usize, unclassified: usize, seconds: f64, reference: bool, replayed: bool, project: bool, live_set: bool, sample_frames: Option<usize>) -> String {
    let mut text = String::new();
    let mut say = |line: &str| {
        text.push_str(line);
        text.push_str("\r\n");
    };
    let title = if source.title.is_empty() { "(no title in the file)" } else { source.title.as_str() };
    say(&format!("UndeadSID export of: {title}"));
    if !source.author.is_empty() {
        say(&format!("By: {}", source.author));
    }
    if !source.released.is_empty() {
        say(&format!("Released: {}", source.released));
    }
    say(&format!("Subsong {} of {}, the first {seconds:.0} seconds.", source.subsong + 1, source.songs.max(1)));
    if let Some(rate) = song.too_many_notes() {
        say("");
        say(&format!("WARNING: {}", too_many_notes_text(rate)));
    }
    say("");
    say(NOTICE);
    say("");
    say("FILES");
    let several = song.chips > 1;
    if several {
        say("  song.mid       the notes, one track per chip and instrument");
        say("  song.sidpatch  the instruments of all chips, one a line");
    } else {
        say("  song.mid       the notes, one track per instrument");
        say("  song.sidpatch  the instruments, one a line, in track order");
    }
    say("  mapping.json   which track plays which instrument, and what was lost");
    if project {
        say("  song.rpp       a REAPER project: every track with its notes and its instrument");
    }
    if live_set {
        say("  song.als       an Ableton Live set: every track with its notes and its instrument");
    }
    if sample_frames.is_some() {
        say("  samples.wav    the tune's sampled sound alone, from the tune's start");
    }
    if reference {
        say("  reference.wav  the tune itself, to compare by ear");
    }
    if replayed {
        say("  replay.wav     song.mid as UndeadSID plays it, one plugin per track, mixed");
    }
    say("");
    if project {
        say("IN REAPER");
        say("  Install UndeadSID, then open song.rpp. Each track has its notes and an");
        say("  UndeadSID that holds the track's instrument with the PROGRAM switch on,");
        say("  on the chip the tune asks for, and with Legato on where the track has tied");
        say("  notes and no chords. Nothing else is needed: the project does");
        say("  not read song.mid or song.sidpatch. It was made after a project saved by");
        say("  REAPER 7.86 on Linux; if a track opens with the plugin's default sound,");
        say("  use the steps below for it.");
        if sample_frames.is_some() {
            say("  The last track plays samples.wav, which must stay beside song.rpp.");
        }
        say("");
    }
    if live_set {
        say("IN ABLETON LIVE");
        say("  Install UndeadSID, then open song.als. Each track has its notes in one");
        say("  clip in the Arrangement and an UndeadSID that holds the track's instrument");
        say("  with the PROGRAM switch on, on the chip the tune asks for, and with Legato");
        say("  on where the track has tied notes and no chords. The set does not read");
        say("  song.mid or song.sidpatch. It was made after a set saved by");
        say("  Live 12.4 beta on macOS and may not open in an older Live.");
        if sample_frames.is_some() {
            say("  It has no track for samples.wav: drag that file to an audio track at the");
            say("  start of the Arrangement.");
        }
        say("");
    }
    say(if project || live_set { "IN ANOTHER DAW" } else { "HOW TO USE IT" });
    if several {
        say("  1. Import song.mid in your DAW. Each track is one instrument on one of");
        say("     the tune's chips, and is named after both: \"sid 2: lead-3\".");
        say("  2. Put one UndeadSID on each track.");
        say("  3. Drop song.sidpatch on the plugin's panel. Its instruments follow the");
        say("     factory patches in the patch selector.");
        say("  4. On each track choose the instrument in the track's name and turn the");
        say("     PROGRAM switch on: the instrument then plays as the tune played it.");
        say("     Off, it is the nearest setting of the knobs, which you can edit.");
        say("     mapping.json has each track's line of the bank as \"bank_patch\".");
    } else {
        say("  1. Import song.mid in your DAW. Each track is one instrument.");
        say("  2. Put one UndeadSID on each track.");
        say("  3. Drop song.sidpatch on the plugin's panel. Its instruments follow the");
        say("     factory patches in the patch selector, in track order.");
        say("  4. On track N choose instrument N and turn the PROGRAM switch on: the");
        say("     instrument then plays as the tune played it. Off, it is the nearest");
        say("     setting of the knobs, which you can edit.");
    }
    say("  5. Save the project. Each plugin keeps its own instrument.");
    if sample_frames.is_some() {
        say("  6. Put samples.wav on an audio track of its own, at the start.");
    }
    if song.patches.len() > MAX_BANK_PATCHES {
        say(&format!("  The panel takes the first {MAX_BANK_PATCHES} instruments of a bank; this one has {}.", song.patches.len()));
    }
    say("");
    say("WHAT THIS IS NOT");
    say("  It is not the tune. It is a reconstruction to edit and build on.");
    if source.kind == "MUS" && source.sids > 1 {
        say("  - Sidplayer music of two files, six voices: the second file (.str) is played as a");
        say("    second song on a second chip. That is assumed, not measured on a stereo player.");
    }
    if source.sids > 1 {
        say(&format!("  - The tune is written for {} chips. The tracks are grouped by chip", source.sids));
        say("    (\"sid 1\", \"sid 2\"), and every plugin is set to the first chip's model.");
        if sample_frames.is_some() {
            say("    samples.wav is the first chip's sampled sound.");
        }
    }
    say(if source.sids > 1 { "  - Each plugin is a chip of its own. In the tune a chip had one filter" } else { "  - Each plugin is a chip of its own. The tune had one chip: one filter" });
    say("    shared by three voices, and voices that could modulate each other.");
    say("  - Timing is the tune's own, in milliseconds. The tempo in the file (60)");
    say("    is not the tune's tempo, so the notes do not sit on your DAW's grid.");
    say("  - A note is as long as the tune held it. Where the tune changed the");
    say("    pitch without a new attack, song.mid has a new note that overlaps the");
    say("    one before by 10 ms, on another track if the instrument changed too.");
    say("    The plugin's Legato parameter (in the DAW's parameter list; off unless");
    say("    set) plays such a note without a new attack when it is the only other");
    say("    note held. mapping.json says for which tracks that is safe (\"legato\"):");
    say("    a track that also plays chords would lose them to it.");
    say("  - Notes are in equal temperament; a tune tuned otherwise is retuned.");
    say("  - An instrument keeps at most 8 waveform steps and 64 pitch steps.");
    say("    mapping.json lists what each instrument lost.");
    match sample_frames {
        Some(frames) => {
            say(&format!("  - samples.wav is the sound the tune plays through the volume register ({:.1} s", frames as f64 / 50.0));
            say("    of it), without the three voices. Samples played another way are not");
            say("    found. Filter movement over time is not exported.");
        }
        None => say("  - Sampled sound and filter movement over time are not exported."),
    }
    if source.video == sid_player::Video::Ntsc {
        say("  - This tune is for an NTSC machine, whose clock and frames are faster than");
        say("    those of the PAL machine the plugin's chip is. The instruments are");
        say("    converted, so notes and instruments keep the tune's pitch and speed.");
    }
    let calls = calls_in(source.frame(), song.frame_cycles);
    if calls > 1 {
        say(&format!("  - This tune runs its player {calls} times a frame. With PROGRAM on the plugin"));
        say("    does the same. As knobs an instrument steps once a frame and misses");
        say("    what the tune did in between.");
    } else if (song.frame_cycles as f64 / source.frame() - 1.0).abs() > 0.02 {
        say(&format!("  - This tune runs its player {:.2} times a frame, on a timer of its own.", source.frame() / song.frame_cycles.max(1) as f64));
        say("    With PROGRAM on the plugin does the same. As knobs an instrument steps");
        say("    once a frame and only follows the tune's speed roughly.");
    }
    say("");
    say("CONTENT");
    say(&format!("  {} notes, {} instruments.", song.notes.len(), song.patches.len()));
    if left_out > 0 {
        say(&format!("  {left_out} notes have no pitch MIDI can name and are not in song.mid."));
    }
    if unclassified > 0 {
        say(&format!("  {unclassified} notes have no instrument; they are on the last track."));
    }
    for (index, track) in tracks.iter().enumerate() {
        say(&format!("  track {:>2}: {:<16} {:>5} notes", index + 1, track.name, track.notes));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_strings_escape_what_json_requires() {
        assert_eq!(quoted("plain"), "\"plain\"");
        assert_eq!(quoted("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(quoted("tab\there"), format!("\"tab{}u0009here\"", '\\'));
    }

    #[test]
    fn the_midi_file_says_whose_tune_it_is_from() {
        // A header, a track with a tempo, and a track with one note.
        let mut plain = b"MThd\0\0\0\x06\0\x01\0\x02\x03\xE8".to_vec();
        for body in [&[0, 0xFF, 0x51, 3, 0x0F, 0x42, 0x40, 0, 0xFF, 0x2F, 0][..], &[0, 0x90, 60, 100, 10, 0x80, 60, 0, 0, 0xFF, 0x2F, 0][..]] {
            plain.extend(b"MTrk");
            plain.extend((body.len() as u32).to_be_bytes());
            plain.extend(body);
        }
        let mut source = Source { title: "Title".to_string(), author: "Someone".to_string(), released: "1987 A Group".to_string(), video: sid_player::Video::Pal, sids: 1, kind: "PSID", songs: 1, subsong: 0, file_bytes: 0, model: ChipModel::Mos6581 };
        let text = label(&source);
        assert_eq!(text, "Derived from the tune: Title, by: Someone, released: 1987 A Group. The rights to the tune stay with its original rights holders.");
        let labelled = with_copyright(plain.clone(), &text);
        assert_eq!(labelled[22..27], [0, 0xFF, 0x02, 0x80 | (text.len() >> 7) as u8, (text.len() & 0x7F) as u8]);
        assert_eq!(&labelled[27..27 + text.len()], text.as_bytes());
        // Still the same notes and tempo to a reader.
        let (before, after) = (reaper::notes(&plain).unwrap(), reaper::notes(&labelled).unwrap());
        assert_eq!((before.tracks, before.micros_per_quarter), (after.tracks, after.micros_per_quarter));
        assert_eq!(with_copyright(b"not MIDI".to_vec(), &text), b"not MIDI");
        (source.title, source.author, source.released) = Default::default();
        assert_eq!(label(&source), "Derived from the tune: a tune without a title. The rights to the tune stay with its original rights holders.");
    }

    #[test]
    fn a_wav_that_would_clip_is_scaled_as_a_whole() {
        let (bytes, gain) = wav(&[0.5, -2.0]);
        assert_eq!(gain, 0.5);
        assert_eq!(bytes.len(), 44 + 4);
        assert_eq!(&bytes[44..], &[0x00, 0x20, 0x01, 0x80]);
        assert_eq!(wav(&[0.25]).1, 1.0);
    }

    #[test]
    fn volume_writes_become_sound_from_the_start() {
        // A square wave on the volume nibble for the second half of a tenth of a second.
        let cycles = 98_525u64;
        let writes: Vec<sid_core::trace::RegWrite> = (0..200).map(|step| sid_core::trace::RegWrite { cycle: cycles / 2 + step * 200, addr: 0x18, val: if step % 2 == 0 { 15 } else { 0 } }).collect();
        let sound = sampled_sound(ChipModel::Mos6581, &writes, cycles, sid_core::PAL_CLOCK_HZ);
        assert!((sound.len() as i64 - REFERENCE_RATE as i64 / 10).abs() <= 2, "{} samples", sound.len());
        let loud = |part: &[f32]| part.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        let half = sound.len() / 2;
        assert!(loud(&sound[half + 200..]) > 10.0 * loud(&sound[half / 2..half - 200]).max(1e-4), "the samples are not where they were written");
        // A slice at a time gives the same sound as one go.
        let mut sliced = SoundRender::new(ChipModel::Mos6581, &writes, cycles * 9, sid_core::PAL_CLOCK_HZ);
        let mut steps = 1;
        while !sliced.step() {
            steps += 1;
        }
        assert!(steps > 2, "{steps} steps");
        assert_eq!(sliced.sound, sampled_sound(ChipModel::Mos6581, &writes, cycles * 9, sid_core::PAL_CLOCK_HZ));
        assert_eq!((Extras::from_bits(5), Extras::from_bits(2).reaper), (Extras { reference: true, reaper: false, samples: true, ableton: false, replay: false }, true));
        assert!(Extras::from_bits(8).ableton && !Extras::from_bits(7).ableton);
    }

    #[test]
    fn what_is_not_a_tune_or_not_in_it_is_refused() {
        assert!(Export::new(b"hello", 0, 60.0, Extras::default()).is_err());
        assert!(Export::new(&[0u8; 200], 0, 60.0, Extras::from_bits(7)).is_err());
        let mut header = vec![0u8; 0x7C + 4];
        header[..4].copy_from_slice(b"PSID");
        header[15] = 1; // one song
        assert!(Export::new(&header, 1, 60.0, Extras::default()).is_err());
        assert!(Export::new(&header, 0, 0.0, Extras::default()).is_err());
        assert!(Export::new(&header, 0, f64::NAN, Extras::default()).is_err());
    }
}
