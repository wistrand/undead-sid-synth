//! Grains of a recording, for the lab's Grains card: `undead-sid`'s granular engine
//! (`sid-grains`, its plan-granular-sid.md) over the writes the page already has. A grain
//! is a whole chip that starts from a point of the tune and follows the tune's own writes.
//!
//! The capture runs the whole recording once and so takes seconds: it is made on the audio
//! thread, since the engine lives there, and only while nothing plays.

use sid_core::analog::OutputPath;
use sid_core::RegWrite;
use sid_grains::{Bus, Capture, Engine, Settings, ONE};

/// The most samples one [Grains::render] gives.
pub const BLOCK: usize = 2048;
/// Checkpoints a second of the tune: the engine's plan's figure.
const CHECKPOINTS: u32 = 200;
/// Chips at once at the most. Each is about 1.5 to 1.8 % of a core in a browser
/// (`undead-sid`'s findings), and a grain that is due with all in use is left out.
pub const GRAINS: usize = 12;
/// One seed, one output.
const SEED: u32 = 0x51D;

/// The longest note of an instrument that is captured, in seconds, and the share of it the
/// note is held for.
const NOTE_SECONDS: f64 = 4.0;
const HELD: f64 = 0.75;

/// One note of one of a song's instruments alone, as a recording to make grains of
/// (`sid_player::capture::instrument_writes`: the format's reference player, voice 1, the
/// note the tune first plays with it): the writes as pairs of words as [Grains::new] takes
/// them, the cycle the recording ends on, and the note as a MIDI number. Many instruments are
/// over long before the note is let go (a drum, a pluck), and grains cut from the silence
/// after are silent: the recording ends where its sound does, as `undead-sid`'s grain page
/// has it; the third of the answer is how long the sound itself is, in cycles. Runs the note
/// once: not on the audio thread.
pub fn instrument(song: &sid_player::song::Song, patch: usize, mos8580: i32) -> Result<(Vec<u32>, u64, u64, Option<u8>), String> {
    use sid_player::capture::{instrument_root, instrument_writes, INSTRUMENT_VOLUME};
    const QUIET: f32 = 0.05;
    let clock = song.clock_hz.max(1);
    let cycles = (NOTE_SECONDS * clock as f64) as u64;
    let writes = instrument_writes(song, patch, None, (cycles as f64 * HELD) as u64, cycles)?;
    // How loud the note is, 5 ms at a time, as it is heard: through the C64's output path and
    // as the spread round the stretch's own middle, not from its lowest to its highest sample.
    // A pulse swept to full width is a level with a needle in it once a period: the needle
    // reaches as far as the wave did and is not heard, and by its reach a lead that is
    // silent after its first second counted as loud for all four (the user, 2026-12-27).
    const RATE: u32 = 48_000;
    const STRETCH: usize = RATE as usize / 200;
    let mut runner = sid_core::SidRunner::with_clock(crate::play::model(mos8580), RATE, clock);
    runner.set_noise_floor(false);
    runner.start_settled(INSTRUMENT_VOLUME);
    for write in &writes {
        runner.enqueue(write.cycle, write.addr, write.val);
    }
    let mut samples = vec![0.0f32; (NOTE_SECONDS * RATE as f64) as usize];
    runner.process(&mut samples);
    OutputPath::c64(RATE as f64).process_buf(&mut samples);
    let peaks: Vec<f32> = samples
        .chunks(STRETCH)
        .map(|stretch| {
            let middle = stretch.iter().sum::<f32>() / stretch.len() as f32;
            (stretch.iter().map(|s| (s - middle) * (s - middle)).sum::<f32>() / stretch.len() as f32).sqrt()
        })
        .collect();
    let top = peaks.iter().copied().fold(0.0, f32::max);
    // The sound ends at its first silence of a fifth of a second, not at the last thing
    // heard: a note that has died away can click when it is let go, seconds later.
    let loud = |p: &f32| *p > top * QUIET;
    let gap = (peaks.len() as f64 * 0.2 / NOTE_SECONDS) as usize;
    let sound = match peaks.iter().position(loud) {
        Some(first) if top > 0.0 => {
            let mut last = first;
            for (at, peak) in peaks.iter().enumerate().skip(first) {
                if loud(peak) {
                    last = at;
                } else if at - last >= gap {
                    break;
                }
            }
            (cycles as u128 * (last as u128 + 1) / peaks.len() as u128) as u64
        }
        _ => cycles,
    };
    let end = (sound + clock as u64 / 10).clamp(clock as u64 / 4, cycles);
    let words = writes.iter().filter(|write| write.cycle < end).flat_map(|write| [write.cycle as u32, write.addr as u32 | (write.val as u32) << 8]).collect();
    Ok((words, end, sound.min(end), instrument_root(song, patch)))
}

pub struct Grains {
    engine: Engine,
    /// The filter all grains share ([Grains::bus]); kept, as [Grains::set] writes all settings.
    bus: Bus,
    /// The stretch the scan and the grains' starts stay in ([Grains::bounds]), in samples; kept as the bus is.
    bounds: Option<[u64; 2]>,
    rate: u32,
    clock: u32,
    /// Each side through the C64's output path after the mix, as the tune's chips are heard.
    paths: [OutputPath; 2],
    left: Vec<f32>,
    right: Vec<f32>,
    /// The grains that sound, for a display: [VIEW] words each.
    views: Vec<u32>,
}

/// Words of a grain in [Grains::view]: its first sample in the recording, the samples it
/// has played, its length in samples, and its number among the grains started.
pub const VIEW: usize = 4;

impl Grains {
    /// `writes`: the recording's, in order, as pairs of words (the cycle, then the register in
    /// the low byte and the value in the next), of one chip. Runs the recording once.
    pub fn new(writes: &[u8], end: u64, mos8580: i32, rate: u32, clock: u32) -> Grains {
        let rate = rate.clamp(8_000, 192_000);
        let word = |at: usize| u32::from_le_bytes([writes[at], writes[at + 1], writes[at + 2], writes[at + 3]]);
        let writes: Vec<RegWrite> = (0..writes.len() / 8).map(|i| (word(i * 8), word(i * 8 + 4))).filter(|(_, word)| word & 255 < 25).map(|(cycle, word)| RegWrite { cycle: cycle as u64, addr: word as u8, val: (word >> 8) as u8 }).collect();
        let capture = Capture::settled(crate::play::model(mos8580), clock, true, Some(sid_player::PSID_DEFAULT_VOLUME), writes, end, CHECKPOINTS);
        let engine = Engine::new(capture, rate, GRAINS, SEED);
        Grains { engine, bus: Bus::default(), bounds: None, rate, clock, paths: [OutputPath::c64(rate as f64), OutputPath::c64(rate as f64)], left: vec![0.0; BLOCK], right: vec![0.0; BLOCK], views: vec![0; GRAINS * VIEW] }
    }

    /// Times in milliseconds, pitches in cents, the density in grains a second, `scan` the
    /// cursor's speed against the tune's. For the grains that start from now on.
    #[allow(clippy::too_many_arguments)]
    pub fn set(&mut self, frozen: bool, scan: f64, length_ms: f64, density: f64, scatter_ms: f64, pitch_cents: f64, detune_cents: f64, cutoff_cents: f64, jitter: f64, level: f64, attack: f64) {
        let rate = self.rate as f64;
        // `as` saturates and takes NaN to zero.
        let samples = |ms: f64| (ms.max(0.0) * rate / 1000.0) as u32;
        let fixed = |x: f64| (x.max(0.0) * ONE as f64) as u32;
        self.engine.set_settings(Settings {
            frozen,
            scan: fixed(scan),
            length: samples(length_ms).max(1),
            density: fixed(density),
            scatter: samples(scatter_ms),
            pitch_cents: pitch_cents as i32,
            detune_cents: detune_cents.max(0.0) as u32,
            cutoff_cents: cutoff_cents as i32,
            jitter: jitter.clamp(0.0, 1.0) as f32,
            // The share of a grain its window rises for: a half is the even window.
            attack: if attack.is_finite() { attack.clamp(0.0, 1.0) as f32 } else { 0.5 },
            level: level.max(0.0) as f32,
            bus: self.bus,
            bounds: self.bounds,
            ..Settings::default()
        });
    }

    /// The filter all grains share, after they are mixed (`sid_grains::Bus`): with `on` a
    /// grain's voices go past its own filter and meet in this one, as the voices of one chip
    /// do. `follow`: cutoff, resonance and mode are the tune's where the cursor is; without,
    /// the three given (the registers' values, `mode` the mode bits of $D418). In force at
    /// once, unlike the rest.
    pub fn bus(&mut self, on: bool, follow: bool, cutoff: u32, resonance: u32, mode: u32) {
        self.bus = Bus { on, follow, cutoff: cutoff.min(2047) as u16, resonance: resonance.min(15) as u8, mode: (mode & 0x70) as u8, drive: 1.0, ..Bus::default() };
        self.engine.set_settings(Settings { bus: self.bus, ..self.engine.settings() });
    }

    /// The stretch of the recording, in cycles, that the scan goes round in and that every
    /// grain starts in, whatever its scatter and its note's place (`Settings::bounds`); the
    /// whole recording where `to` is not after `from`. For one note of an instrument, most of
    /// whose recording is not sound. In force at once.
    pub fn bounds(&mut self, from: f64, to: f64) {
        let sample = |cycles: f64| (cycles.max(0.0) * self.rate as f64 / self.clock as f64) as u64;
        self.bounds = if to > from && from >= 0.0 { Some([sample(from), sample(to).max(sample(from) + 1)]) } else { None };
        self.engine.set_settings(Settings { bounds: self.bounds, ..self.engine.settings() });
    }

    /// With `on`, grains start for held notes only, a stream for each.
    pub fn gated(&mut self, on: bool) {
        self.engine.set_gated(on);
    }

    /// A note held or let go. `absolute`: by its pitch whatever the tune plays there, `cents`
    /// from MIDI note 0; each of its grains has one voice of the three, moved to the note
    /// (`Engine::note_on_at`). Without: `cents` is an interval, and every grain is moved by
    /// it whole, which is right over one instrument's note. Heard only while [Grains::gated] is on.
    pub fn note(&mut self, id: u32, cents: i32, absolute: bool, level: f32, on: bool) {
        if on && absolute {
            self.engine.note_on_at(id, cents, level);
        } else if on {
            self.engine.note_on(id, cents, level);
        } else {
            self.engine.note_off(id);
        }
    }

    /// Where a held note's grains start: `cycles` of the recording from the cursor, either
    /// way (`Engine::note_position`). Kept while the note is held, zero for a new one.
    pub fn note_position(&mut self, id: u32, cycles: f64) {
        self.engine.note_position(id, (cycles * self.rate as f64 / self.clock as f64) as i64);
    }

    /// Puts the cursor on a cycle of the recording.
    pub fn seek(&mut self, cycle: f64) {
        self.engine.seek((cycle.max(0.0) * self.rate as f64 / self.clock as f64) as u64);
    }

    /// The cursor as a cycle of the recording.
    pub fn cursor(&self) -> f64 {
        self.engine.cursor() as f64 * self.clock as f64 / self.rate as f64
    }

    /// Grains that sound now.
    pub fn sounding(&self) -> u32 {
        self.engine.grains().count() as u32
    }

    /// Fills the display's words and returns how many grains they are of. Does not allocate.
    pub fn view(&mut self) -> u32 {
        let mut count = 0;
        for (grain, words) in self.engine.grains().zip(self.views.chunks_exact_mut(VIEW)) {
            words.copy_from_slice(&[grain.start.min(u32::MAX as u64) as u32, grain.age, grain.length, grain.serial as u32]);
            count += 1;
        }
        count
    }

    pub fn views(&self) -> &[u32] {
        &self.views
    }

    /// The output rate, for a display that turns samples into time.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Grains that were due with every chip in use, since the start.
    pub fn dropped(&self) -> f64 {
        self.engine.dropped() as f64
    }

    /// The next `count` samples, at most [BLOCK]: the left side; the right is at [Grains::right].
    pub fn render(&mut self, count: usize) -> &[f32] {
        let count = count.min(BLOCK);
        self.engine.process(&mut self.left[..count], &mut self.right[..count]);
        self.paths[0].process_buf(&mut self.left[..count]);
        self.paths[1].process_buf(&mut self.right[..count]);
        &self.left[..count]
    }

    pub fn right(&self) -> &[f32] {
        &self.right
    }
}
