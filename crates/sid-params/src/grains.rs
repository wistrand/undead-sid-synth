//! The instrument as grains: one note of the patch, captured, and played back as grains
//! by `undead-sid`'s granular engine (`sid-grains`; its plan-granular-sid.md says what a
//! grain is). Each grain is a whole chip that starts from a point of that note.
//!
//! A [Source] is made off the audio thread ([Source::capture] runs the note once and
//! allocates the engine's chips) and handed to [crate::chips::Chips]. Nothing else here
//! allocates. The decisions (user, 2026-12-27) are in agent_docs/architecture-plugin.md.

use sid_core::analog::OutputPath;
use sid_core::{RegWrite, SidRunner};
use sid_grains::{Bus, Capture, Engine, ONE};
use sid_instrument::{ChipModel, Patch};

/// Chips at once at the most: a grain that is due with all in use is left out.
pub const GRAINS: usize = 24;
/// Settings to start from, for the panel's grains page: a name, then length (ms), grains a
/// second, scatter (ms), scan (%, 0 for a position that stands still), detune (cents) and,
/// where it says so, attack (%). They are the granular engine's own presets in `undead-sid`
/// (its plan's and its page's: starting points, not measured choices), less what this
/// instrument has no setting for (a pitch and a cutoff shift, spread, jitter) and inside
/// its ranges: "RAIN" detunes by 700 cents there and "DEEP" is 900 ms long.
pub const PRESETS: [(&str, [i32; 5], Option<i32>); 7] = [
    ("AMBER", [360, 24, 240, 25, 24], None),
    ("GLASS", [520, 26, 65, 0, 9], None),
    ("RAIN", [65, 38, 1000, 25, 100], None),
    ("ORBIT", [590, 18, 400, 25, 14], None),
    ("PAD", [700, 10, 90, 25, 9], Some(35)),
    ("DEEP", [800, 9, 150, 25, 14], Some(45)),
    ("SINGLE", [240, 2, 0, 0, 0], None),
];

/// How long one source goes out and the next comes in where a note is captured again:
/// a cut from one to the other is heard as a click.
const FADE_SECONDS: f32 = 0.03;
/// As `chips::MEND_SECONDS`: the blend over a switched output of the shared filter.
const MEND_SECONDS: f32 = 0.006;
/// Words of [Source::view]: one for the whole, one a grain.
pub const VIEW_WORDS: usize = GRAINS + 1;
/// The note that is captured. A key plays the grains moved by its interval from it.
pub const ROOT: u8 = 60;
/// The note is followed for this long, and held for this share of it.
const NOTE_SECONDS: f64 = 4.0;
const HELD: f64 = 0.75;
const CHECKPOINTS: u32 = 200;
/// One seed, one output.
const SEED: u32 = 0x51D;
const CHUNK: usize = 256;
/// The share of the chips that streams of grains may ask for ([Source::thin]): the grains'
/// gaps are uneven, so that asking for all of them still leaves some out (four keys at 8 a
/// second and 750 ms, 24 asked for: 10 left out in four seconds; at 7, 21 asked for: none;
/// ten keys at 0.85 of the chips: one left out).
const ROOM: f64 = 0.8;
/// A grain is at least this long, in milliseconds.
const SHORTEST_MS: f64 = 20.0;

/// How long the sound of a note is, in cycles from its start, given its register
/// `writes` over `cycles` on a chip that starts settled on `start_volume`. As it is
/// heard: through the C64's output path, 5 ms at a time as the spread round the stretch's
/// own middle, ending at the first silence of a fifth of a second. Not from the lowest to
/// the highest sample, and not to the last thing heard: a pulse swept to full width is a
/// level with a needle in it once a period, as tall as the wave and not heard, and a note
/// that died away can click when it is let go (the lab, 2026-12-27). Runs the note once
/// and allocates.
pub fn sound_cycles(model: ChipModel, clock_hz: u32, start_volume: u8, writes: &[RegWrite], cycles: u64) -> u64 {
    const RATE: u32 = 48_000;
    const STRETCH: usize = RATE as usize / 200;
    const QUIET: f32 = 0.05;
    let clock = clock_hz.max(1);
    let mut runner = SidRunner::with_clock(model, RATE, clock);
    runner.set_noise_floor(false);
    runner.start_settled(start_volume);
    for write in writes {
        runner.enqueue(write.cycle, write.addr, write.val);
    }
    let mut samples = vec![0.0f32; ((cycles as u128 * RATE as u128 / clock as u128) as usize).max(STRETCH)];
    runner.process(&mut samples);
    OutputPath::c64(RATE as f64).process_buf(&mut samples);
    let loudness: Vec<f32> = samples
        .chunks(STRETCH)
        .map(|stretch| {
            let middle = stretch.iter().sum::<f32>() / stretch.len() as f32;
            (stretch.iter().map(|s| (s - middle) * (s - middle)).sum::<f32>() / stretch.len() as f32).sqrt()
        })
        .collect();
    let top = loudness.iter().copied().fold(0.0, f32::max);
    let loud = |level: &f32| *level > top * QUIET;
    let gap = RATE as usize / 5 / STRETCH;
    match loudness.iter().position(loud) {
        Some(first) if top > 0.0 => {
            let mut last = first;
            for (at, level) in loudness.iter().enumerate().skip(first) {
                if loud(level) {
                    last = at;
                } else if at - last >= gap {
                    break;
                }
            }
            (cycles as u128 * (last as u128 + 1) / loudness.len() as u128) as u64
        }
        _ => cycles,
    }
}

/// The grain parameters as the engine takes them ([crate::params::Settings::grains]).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct GrainParams {
    /// Whether notes play grains, where there is a [Source].
    pub on: bool,
    /// A grain's length in milliseconds; never longer than the note's sound.
    pub length_ms: u32,
    /// Grains started a second for each held note.
    pub density: u32,
    /// A grain starts within this much either side of the position, in milliseconds.
    pub scatter_ms: u32,
    /// Where in the note's sound the grains are taken from, 0 to 100.
    pub place: u32,
    /// How fast the position goes round the sound, in percent of the note's own speed;
    /// 0 stands still at `place`.
    pub scan: u32,
    /// The share of a grain its window rises for, in percent.
    pub attack: u32,
    /// Each grain's own pitch, within this many cents either way.
    pub detune: u32,
    /// A note goes through the sound once: its grains start where the key went down
    /// (`place`) and further on as it is held, at `scan`'s speed, and none after the end.
    /// With `scan` 0 a key is a stroke instead: `density` grains, laid over `scatter_ms`,
    /// each the sound from `place` to its end, and damped when the key is let go.
    pub once: bool,
}

impl GrainParams {
    pub const fn new() -> GrainParams {
        GrainParams { on: false, length_ms: 360, density: 24, scatter_ms: 120, place: 15, scan: 0, attack: 30, detune: 12, once: false }
    }
}

impl Default for GrainParams {
    fn default() -> GrainParams {
        GrainParams::new()
    }
}

/// One captured note and the engine that plays grains of it.
pub struct Source {
    engine: Engine,
    rate: u32,
    /// How long the note's sound is, in samples of the capture at `rate`.
    sound: u64,
    paths: [OutputPath; 2],
    /// What was last sent, so that nothing is sent twice.
    /// What the note was captured from ([Source::made_of]), and whether this source is
    /// playing its last grains to their ends instead of fading ([Source::ring_out]).
    made: (ChipModel, Patch, bool),
    ringing: bool,
    sent: Option<(GrainParams, [u16; 4], f32)>,
    /// How far the grains are spread over left and right, 0 to 1 ([Source::set_wide]).
    wide: f32,
    sent_wide: f32,
    /// A stream of grains as it was asked for: the settings, the grains a second for a
    /// key and a grain's length in samples. None while a key is a stroke. Kept so that
    /// the density can follow the held keys ([Source::thin]).
    stream: Option<(sid_grains::Settings, u32, u64)>,
    /// A key is a stroke ([GrainParams::once] with no scan): a few whole grains and no more.
    strike: bool,
    /// Where the position was last put while it stands still.
    placed: Option<u64>,
    held: [u64; 2],
    bend_cents: i32,
    level: f32,
    /// How much of it is heard, 0 to 1, and how that moves each sample: a source comes in
    /// and goes out over [FADE_SECONDS] where another takes its place.
    heard: f32,
    step: f32,
    /// The blend over a switched filter output: samples left, the sound when it began
    /// and the last sample.
    mend: u32,
    mend_from: [f32; 2],
    last: [f32; 2],
    /// Each held note's level (its velocity), kept for when it is started again.
    levels: [f32; 128],
    /// Going through once ([GrainParams::once]): whether, how fast in 16.16 capture samples
    /// a sample, how far a note may go, how far each held note has gone, which have
    /// reached the end (held, and no grains start), and the samples to the next time the
    /// notes' places are moved, every [CHUNK] samples whatever the caller's blocks are.
    once: bool,
    once_speed: u64,
    once_room: u64,
    ages: [u32; 128],
    ended: [u64; 2],
    until_move: usize,
}

impl Source {
    /// Captures [ROOT] as an instrument with `patch` plays it at `sample_rate`
    /// (`sid_instrument::note_writes`) and makes the engine. Runs the note twice and
    /// allocates the engine's chips: never on the audio thread.
    pub fn capture(model: ChipModel, sample_rate: u32, patch: &Patch, tight: bool) -> Source {
        let rate = sample_rate.clamp(8_000, 192_000);
        let clock = sid_core::PAL_CLOCK_HZ as u64;
        let cycles = (NOTE_SECONDS * clock as f64) as u64;
        let note = sid_instrument::note_writes(model, rate, patch, tight, ROOT, 0, (cycles as f64 * HELD) as u64, cycles);
        let clock = note.clock_hz.max(1) as u64;
        let sound = sound_cycles(model, note.clock_hz, note.start_volume, &note.writes, note.cycles);
        // The recording ends a little after the sound, and is never very short.
        let end = (sound + clock / 10).clamp(clock / 4, note.cycles.max(clock / 4));
        let writes: Vec<RegWrite> = note.writes.into_iter().filter(|write| write.cycle < end).collect();
        let capture = Capture::settled(model, note.clock_hz, true, Some(note.start_volume), writes, end, CHECKPOINTS);
        let mut engine = Engine::new(capture, rate, GRAINS, SEED);
        engine.set_gated(true);
        let sound = (sound.min(end) as u128 * rate as u128 / clock as u128) as u64;
        Source { made: Source::made_of(model, patch, tight), ringing: false, engine, rate, sound, paths: [OutputPath::c64(rate as f64), OutputPath::c64(rate as f64)], sent: None, wide: 0.0, sent_wide: 0.0, stream: None, strike: false, placed: None, held: [0; 2], bend_cents: 0, level: 1.0, heard: 1.0, step: 0.0, mend: 0, mend_from: [0.0; 2], last: [0.0; 2], levels: [1.0; 128], once: false, once_speed: 0, once_room: 0, ages: [0; 128], ended: [0; 2], until_move: 0 }
    }

    /// The sample rate the note was captured at: a source for another rate is of no use.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The grain parameters, the patch's filter and the output level, for the grains that
    /// start from now on. The filter is one for all grains, as on the chip, and is the
    /// patch's as it stands now: its cutoff, resonance and outputs are heard at once, where
    /// the rest of the patch is the captured note's. With no output on, each grain keeps
    /// the filter it was captured with. No allocation.
    pub fn set(&mut self, params: &GrainParams, patch: &Patch, level: f32) {
        let mode = (patch.low_pass as u16) << 4 | (patch.band_pass as u16) << 5 | (patch.high_pass as u16) << 6;
        let now = (*params, [patch.cutoff, patch.resonance as u16, mode, patch.voices[0].release as u16], level);
        if self.sent == Some(now) && self.sent_wide == self.wide {
            return;
        }
        self.sent_wide = self.wide;
        // The shared filter's outputs switched: its sound jumps, as the chip's does
        // (`Chips::set_patch`). Blended over in the same way.
        if self.sent.is_some_and(|(_, filter, _)| filter[2] != mode) {
            self.mend = self.mend_samples();
            self.mend_from = self.last;
        }
        self.sent = Some(now);
        let samples = |ms: f64| (ms.max(0.0) * self.rate as f64 / 1000.0) as u64;
        let was = self.strike;
        self.strike = params.once && params.scan == 0;
        if self.strike {
            // A stroke is started by a key and by nothing else. A note that is held when
            // strokes begin (the patch was chosen under it, or this source took it over
            // from the one before) would go on as a stream of whole notes, one a second
            // (found 2026-12-28): it is let go in the engine and stays held here.
            if !was {
                for note in 0..128u8 {
                    if self.holds(note) {
                        self.engine.note_off(note as u32);
                        self.ended[note as usize / 64] |= 1 << (note % 64);
                    }
                }
            }
            // A stroke: a key is Density grains, laid over Scatter, each the sound from
            // Place to its end under a window with a flat top, so that the note's own
            // decay is the only one. Attack is a share of a tenth of a second here, 1 ms
            // at its least: a grain this long would fade in for far too long otherwise.
            // A key let go damps its grains over voice 1's release as it stands, the
            // chip's own times up to three seconds: a damper at 0, a harp at 10.
            const RELEASE_MS: [u32; 16] = [6, 24, 48, 72, 114, 168, 204, 240, 300, 750, 1500, 2400, 3000, 3000, 3000, 3000];
            let sound = self.sound.max(samples(SHORTEST_MS) + 1);
            let start = (sound - samples(SHORTEST_MS)) * params.place.min(100) as u64 / 100;
            let length = sound - start;
            let attack = (samples(params.attack.clamp(1, 99) as f64) as f32 / length as f32).clamp(0.0001, 0.8);
            let count = params.density.clamp(1, GRAINS as u32);
            self.level = level;
            self.engine.set_settings(sid_grains::Settings {
                frozen: true,
                scan: 0,
                length: length.min(u32::MAX as u64) as u32,
                density: ONE,
                scatter: 0,
                detune_cents: params.detune,
                attack,
                release: 0.1,
                burst: count,
                strum: samples(params.scatter_ms as f64) as u32,
                damp: samples(RELEASE_MS[patch.voices[0].release as usize & 15] as f64) as u32,
                jitter: 0.35,
                spread: self.wide,
                bus: Bus { on: mode != 0, follow: false, cutoff: patch.cutoff.min(2047), resonance: patch.resonance.min(15), mode: mode as u8, drive: 1.0, ..Bus::default() },
                bounds: Some([0, start + 1]),
                // Grains that start together and alike add as one wave, not as many.
                level: 0.8 / count as f32,
                ..sid_grains::Settings::default()
            });
            self.stream = None;
            self.once = true;
            self.once_speed = 0;
            if self.placed != Some(start) {
                self.placed = Some(start);
                self.engine.seek(start);
            }
            return;
        }
        // A grain no longer than the sound, and a stretch for its start in which it still
        // ends inside the sound; the scatter no wider than fits.
        let length = samples((params.length_ms as f64).max(SHORTEST_MS)).min(self.sound.max(samples(SHORTEST_MS))).max(1);
        let span = self.sound.saturating_sub(length);
        let scatter = samples(params.scatter_ms as f64).min(span / 2);
        // Going through once the position itself stands at Place, and each note walks on from it.
        let still = params.scan == 0 || span <= self.rate as u64 / 100 || params.once;
        self.level = level;
        self.stream = Some((sid_grains::Settings {
            frozen: still,
            scan: (params.scan as u64 * ONE as u64 / 100) as u32,
            length: length as u32,
            density: params.density.max(1) * ONE,
            scatter: scatter as u32,
            detune_cents: params.detune,
            attack: params.attack.clamp(1, 99) as f32 / 100.0,
            jitter: 0.35,
            spread: self.wide,
            bus: Bus { on: mode != 0, follow: false, cutoff: patch.cutoff.min(2047), resonance: patch.resonance.min(15), mode: mode as u8, drive: 1.0, ..Bus::default() },
            bounds: Some([0, span.max(1)]),
            ..sid_grains::Settings::default()
        }, params.density.max(1), length));
        self.thin();
        // Standing still, the position is Place: a share of the stretch, the scatter's
        // width from its edges. Going round, it is left where it is.
        let place = scatter + (span - 2 * scatter) * params.place.min(100) as u64 / 100;
        self.once_speed = params.scan as u64 * ONE as u64 / 100;
        self.once_room = span.saturating_sub(scatter).saturating_sub(place);
        if params.once != self.once {
            self.once = params.once;
            // Every held note from the start of its way, in either direction of the switch.
            self.ages = [0; 128];
            let ended = std::mem::take(&mut self.ended);
            for note in 0..128u8 {
                if self.holds(note) {
                    if ended[note as usize / 64] >> (note % 64) & 1 == 1 {
                        self.engine.note_on(note as u32, self.cents(note), self.levels[note as usize]);
                    }
                    self.engine.note_position(note as u32, 0);
                }
            }
        }
        if !still {
            self.placed = None;
        } else if self.placed != Some(place) {
            self.placed = Some(place);
            self.engine.seek(place);
        }
    }

    /// How far the grains are spread over left and right, 0 (all in the middle) to 1: each
    /// grain gets a place of its own by a draw, for the grains that start from now on. It
    /// is the instrument's WIDE, which spreads whole chips where chips play. Call it
    /// before [Source::set]. No allocation.
    pub fn set_wide(&mut self, wide: f32) {
        let wide = if wide.is_nan() { 0.0 } else { wide.clamp(0.0, 1.0) };
        if wide != self.wide {
            self.wide = wide;
        }
    }

    /// Sends the stream's settings with the density the held keys leave room for. Each
    /// key starts grains at the density, and all keys share [GRAINS] chips: four keys at
    /// 10 a second and 750 ms want 30, and the ones over were left out as they came, a
    /// quarter of all grains and not evenly (measured 2027-01-02). With more asked for
    /// than [ROOM] of the chips, every key starts fewer, by the same share. A grain's
    /// level follows, so that thinned grains are not quieter. No allocation.
    fn thin(&mut self) {
        let Some((mut settings, density, length)) = self.stream else { return };
        let keys = (0..2).map(|half| (self.held[half] & !self.ended[half]).count_ones()).sum::<u32>().max(1);
        let each = length as f64 / self.rate as f64;
        let asked = keys as f64 * density as f64 * each;
        let room = GRAINS as f64 * ROOM;
        let density = if asked > room { density as f64 * room / asked } else { density as f64 };
        settings.density = (density * ONE as f64) as u32;
        // Many grains are not louder than few.
        settings.level = (1.0 / (density * each).max(1.0).sqrt()) as f32;
        self.engine.set_settings(settings);
    }

    fn mend_samples(&self) -> u32 {
        ((MEND_SECONDS * self.rate as f32) as u32).max(1)
    }

    fn cents(&self, note: u8) -> i32 {
        (note as i32 - ROOT as i32) * 100 + self.bend_cents
    }

    /// A note held: a stream of grains at its interval from [ROOT]. No allocation.
    /// `level`, 0 to 1, is how loud its grains are: the key's velocity. Going through once
    /// ([GrainParams::once]) it starts at the place again.
    pub fn note_on(&mut self, note: u8, level: f32) {
        let note = note.min(127);
        self.held[note as usize / 64] |= 1 << (note % 64);
        self.ended[note as usize / 64] &= !(1 << (note % 64));
        self.levels[note as usize] = level.clamp(0.0, 1.0);
        self.ages[note as usize] = 0;
        self.thin();
        self.engine.note_on(note as u32, self.cents(note), self.levels[note as usize]);
        self.engine.note_position(note as u32, 0);
    }

    /// The level a held note was started with.
    pub fn level_of(&self, note: u8) -> f32 {
        self.levels[note as usize & 127]
    }

    /// Moves each held note's place on by the samples since the last time, when notes go
    /// through once, and ends the ones that reached the end. No allocation.
    fn walk(&mut self, samples: u32) {
        if !self.once || self.strike {
            return;
        }
        for note in 0..128u8 {
            let (word, bit) = (note as usize / 64, 1u64 << (note % 64));
            if self.held[word] & bit == 0 || self.ended[word] & bit != 0 {
                continue;
            }
            // How far it was at the last move: a note just started is at the place, and is
            // never ended before it has sounded, however short the sound is.
            let age = &mut self.ages[note as usize];
            let before = *age;
            *age = age.saturating_add(samples);
            let gone = (before as u64 * self.once_speed) >> 16;
            if self.once_speed > 0 && before > 0 && gone >= self.once_room {
                // The end of the sound: no more grains, and those that sound are its last.
                self.ended[word] |= bit;
                self.engine.note_off(note as u32);
            } else {
                self.engine.note_position(note as u32, gone as i64);
            }
        }
    }

    /// A note let go: its grains that sound play on to their ends. No allocation.
    pub fn note_off(&mut self, note: u8) {
        let note = note.min(127);
        self.held[note as usize / 64] &= !(1 << (note % 64));
        self.ended[note as usize / 64] &= !(1 << (note % 64));
        self.engine.note_off(note as u32);
        self.thin();
    }

    /// The pitch wheel, in cents: the held notes' grains that start from now on.
    pub fn set_bend_cents(&mut self, cents: i32) {
        if cents == self.bend_cents {
            return;
        }
        self.bend_cents = cents;
        for note in 0..128u8 {
            // Not one that has reached its end: it would start again. And none that is a
            // stroke: holding it again strikes it again, so a stroke keeps its pitch.
            if !self.strike && self.held[note as usize / 64] >> (note % 64) & 1 == 1 && self.ended[note as usize / 64] >> (note % 64) & 1 == 0 {
                self.engine.note_on(note as u32, self.cents(note), self.levels[note as usize]);
            }
        }
    }

    /// Every note let go.
    pub fn reset(&mut self) {
        for note in 0..128u8 {
            if self.held[note as usize / 64] >> (note % 64) & 1 == 1 {
                self.engine.note_off(note as u32);
            }
        }
        self.held = [0; 2];
        self.ended = [0; 2];
    }

    /// What a captured note depends on: the chip, whether notes start tight, and the patch
    /// without its filter, which the grains hear as it stands.
    pub fn made_of(model: ChipModel, patch: &Patch, tight: bool) -> (ChipModel, Patch, bool) {
        (model, Patch { cutoff: 0, resonance: 0, low_pass: false, band_pass: false, high_pass: false, bend_range: 0, ..*patch }, tight)
    }

    /// Whether the note was captured from another sound than this.
    pub fn stale(&self, now: &(ChipModel, Patch, bool)) -> bool {
        self.made != *now
    }

    /// Whether a key is a stroke ([GrainParams::once] with no scan), as last set.
    pub fn strikes(&self) -> bool {
        self.strike
    }

    /// Whether nothing of it sounds and nothing will: no key held and no grain.
    pub fn idle(&self) -> bool {
        self.held == [0; 2] && self.engine.grains().next().is_none()
    }

    /// From now on it is going out by playing the grains that sound to their ends: for a
    /// source with no note held, whose tails a fade would cut.
    pub fn ring_out(&mut self) {
        self.ringing = true;
    }

    /// From now on it comes in from silence, or goes out to it, over [FADE_SECONDS].
    pub fn fade(&mut self, out: bool) {
        let step = 1.0 / (FADE_SECONDS * self.rate as f32);
        if out {
            self.step = -step;
        } else {
            self.heard = 0.0;
            self.step = step;
        }
    }

    /// Whether it has gone out.
    pub fn silent(&self) -> bool {
        if self.ringing {
            return self.engine.grains().next().is_none();
        }
        self.step < 0.0 && self.heard <= 0.0
    }

    /// The notes held, one bit per note.
    pub fn held(&self) -> [u64; 2] {
        self.held
    }

    /// Whether a note is held.
    pub fn holds(&self, note: u8) -> bool {
        self.held[(note as usize & 127) / 64] >> (note % 64) & 1 == 1
    }

    /// The grains that sound, for a display ([VIEW_WORDS] words, no allocation). The first
    /// word: how many (low 16 bits), where the position is (the next 16) and where the
    /// sound ends (the next), both as a share of the recording in 65536ths, how many
    /// grains were left out so far for want of a free chip (the next 15, going round), and
    /// the top bit set. Then one word a grain: where it starts and how long it is, as such shares,
    /// how much of it has played (a share of itself), and its number among those started.
    pub fn view(&self) -> [u64; VIEW_WORDS] {
        let total = self.engine.capture().samples(self.rate).max(1);
        let share = |samples: u64| (samples.min(total) * 65_535 / total) & 0xFFFF;
        let mut words = [0u64; VIEW_WORDS];
        let mut count = 0;
        for (grain, word) in self.engine.grains().zip(words[1..].iter_mut()) {
            let played = grain.age as u64 * 65_535 / grain.length.max(1) as u64;
            *word = share(grain.start) | share(grain.length as u64) << 16 | (played & 0xFFFF) << 32 | (grain.serial & 0xFFFF) << 48;
            count += 1;
        }
        words[0] = count | share(self.engine.cursor()) << 16 | share(self.sound) << 32 | (self.engine.dropped() & 0x7FFF) << 48 | 1 << 63;
        words
    }

    /// Adds the next samples to both sides; the slices are taken to their shorter length.
    /// Always run while there is a source, whether a note is held or not, so that the
    /// sound never depends on the block size. No allocation.
    pub fn render_add(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        let (mut l, mut r) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
        let mut done = 0;
        while done < len {
            if self.until_move == 0 {
                self.walk(CHUNK as u32);
                self.until_move = CHUNK;
            }
            let n = (len - done).min(self.until_move);
            self.until_move -= n;
            self.engine.process(&mut l[..n], &mut r[..n]);
            self.paths[0].process_buf(&mut l[..n]);
            self.paths[1].process_buf(&mut r[..n]);
            for i in 0..n {
                // A stacked note is three voices where another is one: as loud as that one.
                let gain = self.level * self.heard * if self.made.1.stack { 0.5 } else { 1.0 };
                let mut now = [l[i] * gain, r[i] * gain];
                if self.mend > 0 {
                    let gone = 1.0 - self.mend as f32 / self.mend_samples() as f32;
                    let share = 0.5 - 0.5 * (std::f32::consts::PI * gone).cos();
                    for side in 0..2 {
                        now[side] = self.mend_from[side] + (now[side] - self.mend_from[side]) * share;
                    }
                    self.mend -= 1;
                }
                self.last = now;
                left[done + i] += now[0];
                right[done + i] += now[1];
                self.heard = (self.heard + self.step).clamp(0.0, 1.0);
            }
            done += n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keys held for four seconds as grains of 750 ms, ten a second for a key, with WIDE
    /// at `wide`: both sides, and how many grains were left out.
    fn chord(keys: &[u8], wide: f32) -> (Vec<f32>, Vec<f32>, u64) {
        let patch = Patch::default();
        let mut source = Source::capture(ChipModel::Mos8580, RATE, &patch, true);
        source.set_wide(wide);
        source.set(&GrainParams { on: true, length_ms: 750, density: 10, scatter_ms: 400, place: 40, ..GrainParams::new() }, &patch, 0.7);
        keys.iter().for_each(|key| source.note_on(*key, 1.0));
        let (mut left, mut right) = (vec![0.0f32; 4 * RATE as usize], vec![0.0f32; 4 * RATE as usize]);
        left.chunks_mut(480).zip(right.chunks_mut(480)).for_each(|(l, r)| source.render_add(l, r));
        let left_out = source.view()[0] >> 48 & 0x7FFF;
        (left, right, left_out)
    }

    #[test]
    fn a_chord_asks_for_no_more_grains_than_there_are_chips() {
        // Four keys want 30 grains of 24: a quarter of them were left out, as they came.
        for keys in [&[60u8][..], &[48, 52, 55, 59], &[36, 40, 43, 47, 48, 52, 55, 59, 60, 64]] {
            let (left, _, left_out) = chord(keys, 0.0);
            assert_eq!(left_out, 0, "{} keys", keys.len());
            assert!(left.iter().any(|sample| sample.abs() > 0.02), "{} keys are heard", keys.len());
        }
    }

    #[test]
    fn wide_spreads_the_grains_over_the_sides() {
        let (left, right, _) = chord(&[60], 0.0);
        assert!(left == right, "in the middle without it");
        let (left, right, _) = chord(&[60], 1.0);
        let apart = left.iter().zip(&right).map(|(l, r)| (l - r).abs()).fold(0.0f32, f32::max);
        assert!(apart > 0.02, "the sides differ by {apart}");
    }

    #[test]
    fn the_view_fits_the_editors_monitor() {
        assert_eq!(VIEW_WORDS, sid_editor::monitor::GRAIN_WORDS);
    }
    use crate::params::{self, index_of};
    use crate::player::Player;

    const RATE: u32 = 48_000;

    fn played(block: usize, on: bool) -> Vec<f32> {
        let mut player = Player::new(RATE);
        let mut plain = params::default_plain();
        plain[index_of(params::GRAINS).unwrap()] = on as i32;
        player.set_plain(&plain);
        player.capture_grains(RATE);
        let mut out = vec![0.0f32; RATE as usize];
        let half = out.len() / 2;
        player.note(57, true);
        let (held, after) = out.split_at_mut(half);
        held.chunks_mut(block).for_each(|chunk| player.render(chunk));
        player.note(57, false);
        after.chunks_mut(block).for_each(|chunk| player.render(chunk));
        out
    }

    #[test]
    fn a_note_plays_grains_and_the_block_size_does_not_matter() {
        let (small, large) = (played(64, true), played(997, true));
        assert!(small.iter().any(|sample| sample.abs() > 0.05), "the grains are heard");
        assert!(small == large, "the same sound at any block size");
        assert!(small != played(64, false), "and it is not the chip's own note");
    }

    #[test]
    fn the_sound_of_a_note_ends_where_it_is_no_longer_heard() {
        let patch = crate::params::Settings::new().patch;
        let clock = sid_core::PAL_CLOCK_HZ as u64;
        let note = sid_instrument::note_writes(ChipModel::Mos6581, RATE, &patch, true, ROOT, 0, clock, 4 * clock);
        let sound = sound_cycles(ChipModel::Mos6581, note.clock_hz, note.start_volume, &note.writes, note.cycles);
        // Held for a second and then let go: the sound is at least that and not all four.
        assert!(sound >= clock && sound < 4 * clock, "{sound}");
    }
}
