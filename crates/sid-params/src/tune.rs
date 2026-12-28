//! Instruments taken from a tune, as knob patches.
//!
//! `sid-player` runs a `.sid` file and clusters the per-note register programs it sees
//! into patches. [to_knobs] converts one to this instrument's parameters, so it shows on
//! the panel and every knob works, at the price of what knobs cannot say (measured in
//! "History" in agent_docs/architecture-tune-patches.md).
//!
//! Never write what this extracts into the repository, and never bundle it: it is derived
//! from the tune. A user's own project may hold it, as any parameter values.
//!
//! Not for the audio thread: extraction runs the tune's 6502 code and allocates.

use sid_instrument::{PitchProgram, Program, PulseProgram, PROGRAM_ARP_STEPS, PROGRAM_PITCH_STEPS, PROGRAM_SPEED_ONE, PROGRAM_WAVE_STEPS};
use sid_player::patch::{FilterProg, Patch, PitchProg, PitchStep, PulseProg, Swell, TableEnd};

use crate::params::{self, COUNT};

/// How much of the tune the extractor listens to, and how many patches it returns.
const EXTRACT_SECONDS: f64 = 60.0;
const MAX_PATCHES: usize = 9;

/// Parameters a patch from a tune leaves alone, as the factory patches do.
pub const NOT_IN_A_PATCH: [u32; 17] = [
    params::MODEL,
    params::LEVEL,
    params::BEND_RANGE,
    params::PITCH_BEND,
    params::LEGATO,
    params::CHIPS,
    params::SPREAD,
    params::TIGHT,
    params::GRAINS,
    params::GRAIN_LENGTH,
    params::GRAIN_DENSITY,
    params::GRAIN_SCATTER,
    params::GRAIN_PLACE,
    params::GRAIN_SCAN,
    params::GRAIN_ATTACK,
    params::GRAIN_DETUNE,
    params::GRAIN_ONCE,
];

/// Instruments as a tune had them, and how often the tune called its player: what one
/// step of their programs lasts.
pub struct Instruments {
    /// Most used first, each with the number of notes that used it (0 from a bank).
    pub patches: Vec<(Patch, usize)>,
    /// The same instruments as version 1 of the bank format has them, one for each of
    /// `patches`, with what those have no place for: envelope steps under the gate, a
    /// cutoff that moves, pitch steps in register units. From a tune or a version 1
    /// bank; empty from a version 0 bank. [program_of] plays them.
    pub programs: Vec<sid_player::bank::Patch>,
    /// Cycles of the plugin's chip (PAL) between two calls of the tune's player. A PAL frame
    /// for most tunes; for an NTSC tune see [on_pal].
    pub frame_cycles: u32,
}

impl Instruments {
    /// Patch `index` as the instrument's register program, at the tune's own speed.
    pub fn program(&self, index: usize) -> (Program, Vec<String>) {
        program_of(&self.patches[index].0, self.programs.get(index), self.frame_cycles)
    }

    /// Patch `index` as knob values. The knobs' modulation steps once a frame, so a patch
    /// of a tune that stepped more often is re-timed first ([at_frame_rate]).
    pub fn knobs(&self, index: usize) -> Knobs {
        to_knobs(&at_frame_rate(&self.patches[index].0, self.frame_cycles))
    }
}

/// A song for the plugin's chip, which is always on the PAL clock: the same notes at the
/// same times and pitches. An NTSC tune's song counts cycles of a faster clock, and what
/// its patches hold as register values (a fixed pitch, a slide's step, a swell's growth) is
/// for that clock. Cycle counts are made PAL ones and those values scaled, so that every
/// step lasts as long and every pitch is the same. A PAL tune's song is returned as it is.
///
/// A step of such a song's programs is then no PAL frame (16,468 cycles for a tune called
/// once an NTSC frame), which [program_speed] and [at_frame_rate] take as any other rate.
pub fn on_pal(mut song: sid_player::song::Song) -> sid_player::song::Song {
    let (from, to) = (song.clock_hz.max(1) as u128, sid_core::PAL_CLOCK_HZ as u128);
    if from == to {
        return song;
    }
    let cycles = |count: u64| ((count as u128 * to + from / 2) / from) as u64;
    let register = |value: f64| (value * from as f64 / to as f64).round();
    let signed = |value: i16| register(value as f64).clamp(i16::MIN as f64, i16::MAX as f64) as i16;
    for program in &mut song.programs {
        scale_registers(program, from as f64 / to as f64);
    }
    for one in &mut song.filter {
        one.cycle = cycles(one.cycle);
    }
    for patch in &mut song.patches {
        match &mut patch.pitch {
            PitchProg::Table { steps, end } => {
                for step in steps.iter_mut() {
                    if let PitchStep::Abs(value) = step {
                        *value = register(*value as f64).min(u16::MAX as f64) as u16;
                    }
                }
                if let TableEnd::Slide { step, .. } = end {
                    *step = signed(*step);
                }
            }
            PitchProg::Swell(swell) => swell.growth = signed(swell.growth),
            _ => {}
        }
    }
    for note in &mut song.notes {
        (note.start_cycle, note.end_cycle) = (cycles(note.start_cycle), cycles(note.end_cycle));
    }
    song.frame_cycles = cycles(song.frame_cycles as u64).max(1) as u32;
    song.duration_cycles = cycles(song.duration_cycles);
    song.clock_hz = sid_core::PAL_CLOCK_HZ;
    song
}

/// [Program::speed] for a tune that calls its player every `frame_cycles` chip cycles:
/// program ticks for each of the instrument's 50 ticks a second, in 1/256.
pub fn program_speed(frame_cycles: u32) -> u16 {
    let speed = (sid_player::PAL_FRAME_CYCLES as f64 * PROGRAM_SPEED_ONE as f64 / frame_cycles.max(1) as f64).round();
    // What the instrument reads: 1/16 to 16.
    speed.clamp(PROGRAM_SPEED_ONE as f64 / 16.0, PROGRAM_SPEED_ONE as f64 * 16.0) as u16
}

/// The instruments of a `.sid` file's subsong (0 is the first).
pub fn extract(bytes: &[u8], subsong: u32) -> Result<Instruments, String> {
    let mut extraction = Extraction::new(bytes, subsong)?;
    while extraction.step() < 1.0 {}
    extraction.finish()
}

/// Tune frames played by one [Extraction::step]: 10 to 15 ms of work, so the panel keeps
/// drawing; a minute of tune is then 100 steps.
const FRAMES_PER_STEP: u32 = 30;

/// [extract] a slice at a time, for a caller that draws in between.
pub struct Extraction(sid_player::extract::Extractor);

impl Extraction {
    pub fn new(bytes: &[u8], subsong: u32) -> Result<Extraction, String> {
        sid_player::extract::Extractor::new(bytes, subsong, EXTRACT_SECONDS, MAX_PATCHES).map(Extraction)
    }

    /// Plays a little more of the tune. Returns how far it has come, 0 to 1; at 1
    /// [Extraction::finish] is due.
    pub fn step(&mut self) -> f32 {
        self.0.step(FRAMES_PER_STEP)
    }

    /// The instruments as the tune had them, with the tune's call rate.
    pub fn finish(self) -> Result<Instruments, String> {
        // The song, not the plain list: only the song says how often the player ran.
        let song = on_pal(self.0.finish_song()?);
        let ranked: Vec<(Patch, usize)> = song
            .patches
            .iter()
            .enumerate()
            .take(MAX_PATCHES)
            .map(|(index, patch)| (patch.clone(), song.notes.iter().filter(|note| note.patch == Some(index)).count()))
            .collect();
        if ranked.is_empty() {
            return Err(format!("no instrument found in the first {EXTRACT_SECONDS} s"));
        }
        let programs = if song.programs.len() == song.patches.len() { song.programs.iter().take(MAX_PATCHES).cloned().collect() } else { Vec::new() };
        Ok(Instruments { patches: ranked, programs, frame_cycles: song.frame_cycles })
    }
}

/// How many times a frame a tune calls its player, given the cycles between two calls:
/// 1 for most tunes, 2 or 4 for a "multispeed" one. 1 also for a call rate that is not
/// a whole number of calls a frame (a tune on a timer of its own), which is played as
/// it is: its programs then run up to a few percent off, or, for a tune slower than the
/// frame, faster than it did.
pub fn calls_per_frame(frame_cycles: u32) -> u32 {
    calls_in(sid_player::PAL_FRAME_CYCLES as f64, frame_cycles)
}

/// [calls_per_frame] for a frame of `frame` cycles: an NTSC tune's own frame, to say how it
/// called its player.
pub fn calls_in(frame: f64, frame_cycles: u32) -> u32 {
    let ratio = frame / frame_cycles.max(1) as f64;
    let whole = ratio.round();
    if (2.0..=16.0).contains(&whole) && (ratio - whole).abs() < 0.05 * whole {
        whole as u32
    } else {
        1
    }
}

/// The longest program, in frames, that re-timing looks at: five seconds.
const RETIME_FRAMES: usize = 250;

/// A patch whose programs step every `frame_cycles` chip cycles, as one whose programs
/// step once a PAL frame. For knob mode, whose modulation steps 50 times a second
/// whatever the tune did; a register program keeps the tune's own steps and plays them
/// at [program_speed].
///
/// A tune that calls its player several times a frame has programs that move that many
/// times faster than a frame. Played a step a frame they would run that many times too
/// slowly. Every program is therefore sampled at the frame's rate: the instrument plays
/// what the tune's voice was doing at each frame's start and misses what happened in
/// between (a one-call noise click after the first, an arpeggio faster than the frame).
/// Rates per step are multiplied instead, which loses nothing.
pub fn at_frame_rate(patch: &Patch, frame_cycles: u32) -> Patch {
    let calls = calls_per_frame(frame_cycles) as usize;
    if calls == 1 {
        // A tune on a timer of its own: not a whole number of calls a frame.
        let ratio = sid_player::PAL_FRAME_CYCLES as f64 / frame_cycles.max(1) as f64;
        return if (ratio - 1.0).abs() > 0.02 && (1.0 / 16.0..=16.0).contains(&ratio) { at_ratio(patch, ratio) } else { patch.clone() };
    }
    let mut out = patch.clone();

    // Waveform steps: the control byte in force at the start of each frame.
    let fast: Vec<u8> = patch.wave.iter().flat_map(|(control, frames)| std::iter::repeat(*control).take((*frames).max(1) as usize)).take(RETIME_FRAMES * calls).collect();
    let mut wave: Vec<(u8, u8)> = Vec::new();
    for control in fast.iter().step_by(calls) {
        match wave.last_mut() {
            Some((last, frames)) if *last == *control && *frames < u8::MAX => *frames += 1,
            _ => wave.push((*control, 1)),
        }
    }
    // The last step sustains: it is the tune's last, whether or not a frame began on it.
    if let (Some(last), Some(end)) = (wave.last().copied(), patch.wave.last().copied()) {
        if last.0 != end.0 {
            wave.push((end.0, 1));
        }
    }
    if !wave.is_empty() {
        // Once round: the knobs, which this is for, keep only the last step.
        (out.wave, out.wave_loop) = (wave, None);
    }

    let faster = |delta: i16| (delta as i32 * calls as i32).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    out.pulse = match patch.pulse {
        PulseProg::Sweep { start, delta } => PulseProg::Sweep { start, delta: faster(delta) },
        PulseProg::Wrap { start, delta } => PulseProg::Wrap { start, delta: faster(delta) },
        PulseProg::Pwm { lo, hi, delta } => PulseProg::Pwm { lo, hi, delta: faster(delta) },
        ref other => other.clone(),
    };

    out.pitch = match &patch.pitch {
        PitchProg::Steady => PitchProg::Steady,
        PitchProg::Drum { total_st, per_frame_st } => PitchProg::Drum { total_st: *total_st, per_frame_st: per_frame_st * calls as f32 },
        PitchProg::Vib { depth_st, period_frames } => PitchProg::Vib { depth_st: *depth_st, period_frames: (period_frames / calls as f32).max(1.0) },
        PitchProg::Arp { offsets, frames_per_step } => {
            // As a table, so that a step shorter than a frame is sampled, not stretched.
            let steps: Vec<PitchStep> = offsets.iter().flat_map(|offset| std::iter::repeat(PitchStep::Rel(*offset as i16 * 100)).take((*frames_per_step).max(1) as usize)).collect();
            retimed_table(&steps, TableEnd::Loop(0), calls)
        }
        PitchProg::Table { steps, end } => retimed_table(steps, *end, calls),
        PitchProg::Swell(swell) => PitchProg::Swell(retimed_swell(swell, calls as f64)),
    };
    out
}

/// [at_frame_rate] for a tune that calls its player `ratio` times a frame, `ratio` not
/// being a whole number: the same sampling, but a frame begins on a different part of a
/// step each time, so a loop is given the nearest whole number of frames and drifts
/// against the tune's. Good enough for the knobs, which is all that uses it.
fn at_ratio(patch: &Patch, ratio: f64) -> Patch {
    let mut out = patch.clone();
    let fast: Vec<u8> = patch.wave.iter().flat_map(|(control, frames)| std::iter::repeat(*control).take((*frames).max(1) as usize)).take((RETIME_FRAMES as f64 * ratio) as usize + 1).collect();
    let mut wave: Vec<(u8, u8)> = Vec::new();
    for control in (0..RETIME_FRAMES).map_while(|frame| fast.get((frame as f64 * ratio) as usize)) {
        match wave.last_mut() {
            Some((last, frames)) if *last == *control && *frames < u8::MAX => *frames += 1,
            _ => wave.push((*control, 1)),
        }
    }
    if let (Some(last), Some(end)) = (wave.last().copied(), patch.wave.last().copied()) {
        if last.0 != end.0 {
            wave.push((end.0, 1));
        }
    }
    if !wave.is_empty() {
        // Once round: the knobs, which this is for, keep only the last step.
        (out.wave, out.wave_loop) = (wave, None);
    }
    let faster = |delta: i16| (delta as f64 * ratio).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
    out.pulse = match patch.pulse {
        PulseProg::Sweep { start, delta } => PulseProg::Sweep { start, delta: faster(delta) },
        PulseProg::Wrap { start, delta } => PulseProg::Wrap { start, delta: faster(delta) },
        PulseProg::Pwm { lo, hi, delta } => PulseProg::Pwm { lo, hi, delta: faster(delta) },
        ref other => other.clone(),
    };
    out.pitch = match &patch.pitch {
        PitchProg::Steady => PitchProg::Steady,
        PitchProg::Drum { total_st, per_frame_st } => PitchProg::Drum { total_st: *total_st, per_frame_st: per_frame_st * ratio as f32 },
        PitchProg::Vib { depth_st, period_frames } => PitchProg::Vib { depth_st: *depth_st, period_frames: (period_frames / ratio as f32).max(1.0) },
        PitchProg::Arp { offsets, frames_per_step } => {
            let steps: Vec<PitchStep> = offsets.iter().flat_map(|offset| std::iter::repeat(PitchStep::Rel(*offset as i16 * 100)).take((*frames_per_step).max(1) as usize)).collect();
            resampled_table(&steps, TableEnd::Loop(0), ratio)
        }
        PitchProg::Table { steps, end } => resampled_table(steps, *end, ratio),
        PitchProg::Swell(swell) => PitchProg::Swell(retimed_swell(swell, ratio)),
    };
    out
}

/// A vibrato that grows, at `ratio` steps a frame. Its count moves by one a frame whatever
/// the rate, so it gets fewer counts of a larger size: as wide, as fast and growing as much
/// a second, to the nearest whole count.
fn retimed_swell(swell: &Swell, ratio: f64) -> Swell {
    let span = (swell.high as f64 - swell.low as f64).max(1.0);
    let low = (swell.low as f64 / ratio).round().clamp(-128.0, 126.0);
    let high = (low + (span / ratio).round().max(1.0)).min(127.0);
    let larger = span / (high - low);
    let frames = |steps: u8| (steps as f64 / ratio).ceil().min(255.0) as u8;
    let size = |value: i16, by: f64| (value as f64 * by).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
    Swell { delay: frames(swell.delay), low: low as i8, high: high as i8, start: frames(swell.start), depth: size(swell.depth, larger), growth: size(swell.growth, larger * ratio), frames: frames(swell.frames) }
}

/// A pitch table sampled every `ratio` steps, `ratio` not being a whole number.
fn resampled_table(steps: &[PitchStep], end: TableEnd, ratio: f64) -> PitchProg {
    let len = steps.len();
    if len == 0 {
        return PitchProg::Steady;
    }
    // The steps on which a frame begins, before step `until`.
    let sampled = |until: usize| (0..RETIME_FRAMES).map(|frame| (frame as f64 * ratio) as usize).take_while(|at| *at < until).collect::<Vec<usize>>();
    let ended = |mut at: Vec<usize>| {
        // The table stays on, or slides from, its last step: that step must be there.
        if at.last() != Some(&(len - 1)) {
            at.push(len - 1);
        }
        at.into_iter().map(|at| steps[at]).collect::<Vec<PitchStep>>()
    };
    match end {
        TableEnd::Loop(from) if from < len => {
            let mut out: Vec<PitchStep> = sampled(from).into_iter().map(|at| steps[at]).collect();
            let back = out.len();
            let frames = (((len - from) as f64 / ratio).round() as usize).clamp(1, RETIME_FRAMES);
            out.extend((0..frames).map(|frame| steps[from + ((frame as f64 * ratio) as usize).min(len - from - 1)]));
            PitchProg::Table { steps: out, end: TableEnd::Loop(back) }
        }
        TableEnd::Slide { step, frames } => {
            let step = (step as f64 * ratio).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
            let frames = if frames == 0 { 0 } else { ((frames as f64 / ratio).ceil() as u16).max(1) };
            PitchProg::Table { steps: ended(sampled(len)), end: TableEnd::Slide { step, frames } }
        }
        _ => PitchProg::Table { steps: ended(sampled(len)), end: TableEnd::Hold },
    }
}

/// A pitch table sampled every `calls` steps.
fn retimed_table(steps: &[PitchStep], end: TableEnd, calls: usize) -> PitchProg {
    let len = steps.len();
    if len == 0 {
        return PitchProg::Steady;
    }
    // The ages, in the tune's own steps, at which a frame begins.
    let frames_within = |until: usize| (0..until).step_by(calls).map(|age| steps[age]).collect::<Vec<_>>();
    match end {
        TableEnd::Loop(from) if from < len => {
            // Before the loop as it comes; then the loop until a frame begins on a step
            // it has begun on before, which is where the sampled table loops to.
            let cycle = len - from;
            let step_at = |age: usize| steps[if age < len { age } else { from + (age - len) % cycle }];
            let mut out = Vec::new();
            let mut seen: Vec<(usize, usize)> = Vec::new();
            let mut age = 0;
            loop {
                if age >= from {
                    let phase = (age - from) % cycle;
                    if let Some((_, at)) = seen.iter().find(|(earlier, _)| *earlier == phase) {
                        return PitchProg::Table { steps: out, end: TableEnd::Loop(*at) };
                    }
                    seen.push((phase, out.len()));
                }
                if out.len() >= RETIME_FRAMES {
                    return PitchProg::Table { steps: out, end: TableEnd::Hold };
                }
                out.push(step_at(age));
                age += calls;
            }
        }
        TableEnd::Slide { step, frames } => {
            let mut out = frames_within(len);
            // The slide starts from the table's last step, so that step must be there.
            if (len - 1) % calls != 0 {
                out.push(steps[len - 1]);
            }
            let step = (step as i32 * calls as i32).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            // 0 frames means for as long as the note is held: it stays 0.
            let frames = if frames == 0 { 0 } else { frames.div_ceil(calls as u16).max(1) };
            PitchProg::Table { steps: out, end: TableEnd::Slide { step, frames } }
        }
        _ => {
            let mut out = frames_within(len);
            // The table stays on its last step, whether or not a frame began on it.
            if (len - 1) % calls != 0 {
                out.push(steps[len - 1]);
            }
            PitchProg::Table { steps: out, end: TableEnd::Hold }
        }
    }
}

/// The most patches taken from a bank, and the most characters of a patch's name shown.
pub const MAX_BANK_PATCHES: usize = 64;
pub const NAME_CHARS: usize = 14;

/// The patches of a `.sidpatch` bank, or None if the bytes are not one. Version 1 of the
/// format is JSON and begins with `{` ([bank_v1]). Version 0 is text, one `patch ...` line
/// each with `#` comments, and not one if it is not text, has a line that is not a patch
/// line, or no patch that parses. The first [MAX_BANK_PATCHES] are taken.
///
/// A patch line this build cannot read (a bank from a newer build, say) keeps its place
/// as a plain patch with `?` after its name: an exported song's track N plays line N, so
/// dropping the line would shift every instrument after it.
pub fn bank(bytes: &[u8]) -> Option<Instruments> {
    let text = std::str::from_utf8(bytes).ok()?;
    // As `undead-sid`'s reader tells the versions apart.
    if text.trim_start_matches([' ', '\t', '\n', '\r', '\u{FEFF}']).starts_with('{') {
        return bank_v1(text.trim_start_matches('\u{FEFF}'));
    }
    let (mut patches, mut read) = (Vec::new(), 0);
    let mut frame_cycles = sid_player::PAL_FRAME_CYCLES as u32;
    for line in text.lines() {
        if let Some(cycles) = bank_frame_cycles(line) {
            frame_cycles = cycles;
        }
        let content = line.split('#').next().unwrap_or("").trim();
        let mut words = content.split_whitespace();
        match words.next() {
            None => continue,
            Some("patch") => {}
            Some(_) => return None,
        }
        // A patch with no waveform step has nothing a program can hold a place for.
        let patch = match Patch::parse_line(line) {
            Ok(Some(patch)) if !patch.wave.is_empty() => {
                read += 1;
                patch
            }
            _ => {
                let name: String = words.next().unwrap_or("unreadable").chars().filter(char::is_ascii_graphic).take(NAME_CHARS - 1).collect();
                Patch::parse_line(&format!("patch {name}? 0000 41 - steady -")).ok()??
            }
        };
        if patches.len() < MAX_BANK_PATCHES {
            patches.push(patch);
        }
    }
    // A bank from a tune that calls its player several times a frame says so.
    (read > 0).then(|| Instruments { patches: patches.into_iter().map(|patch| (patch, 0)).collect(), programs: Vec::new(), frame_cycles })
}

/// A version 1 bank (`undead-sid`'s docs/sidpatch.md, read by [sid_player::bank::Bank::parse])
/// as the patches the plugin plays. The plugin's knobs are made from a version 0 patch,
/// which holds less ([as_version0]); its register program gets the rest from the version
/// 1 patch ([program_of]). A patch the reader could not take keeps its place, as in
/// version 0, with `?` after its name.
/// None if the file cannot be read at all or has no patch that can be.
///
/// The bank's own rate and clock are used. A patch that names another rate or clock than
/// its bank is played at the bank's: the plugin has one rate for a bank.
fn bank_v1(text: &str) -> Option<Instruments> {
    use sid_player::bank::{Bank, Clock};
    let bank = Bank::parse(text).ok()?;
    if !bank.patches.iter().any(|slot| slot.patch.is_ok()) {
        return None;
    }
    // Register values of an NTSC bank are for the faster clock: for the plugin's chip,
    // which is on the PAL clock, they are scaled as [on_pal] scales a song's.
    let scale = bank.clock.hz() as f64 / Clock::Pal.hz() as f64;
    let (mut patches, mut programs) = (Vec::new(), Vec::new());
    for slot in bank.patches.iter().take(MAX_BANK_PATCHES) {
        let name: String = slot.name.chars().filter(char::is_ascii_graphic).take(NAME_CHARS - 1).collect();
        let name = if name.is_empty() { "patch".to_string() } else { name };
        let (name, mut program) = match &slot.patch {
            Ok(patch) => (name, patch.clone()),
            Err(_) => (format!("{name}?"), sid_player::bank::Patch::placeholder()),
        };
        scale_registers(&mut program, scale);
        patches.push((as_version0(&name, &program), 0));
        programs.push(program);
    }
    let rate = bank.rate.unwrap_or(bank.clock.frame_cycles());
    Some(Instruments { patches, programs, frame_cycles: sid_player::play::call_cycles(rate, bank.clock, Clock::Pal).max(1) })
}

/// Makes a patch for a clock `factor` times as fast one for the slower clock: every
/// register value in it times `factor`, for the same pitches on the plugin's chip.
fn scale_registers(patch: &mut sid_player::bank::Patch, factor: f64) {
    use sid_player::bank::{Modulator, Pitch, PitchEnd, PitchStep as Step};
    if factor == 1.0 {
        return;
    }
    let scaled = |value: f64, low: f64, high: f64| (value * factor).round().clamp(low, high);
    let signed = |value: i16| scaled(value as f64, i16::MIN as f64, i16::MAX as f64) as i16;
    let table = |steps: &mut Vec<Step>, end: &mut PitchEnd| {
        for step in steps.iter_mut() {
            match step {
                Step::Register(value) => *value = scaled(*value as f64, 0.0, u16::MAX as f64) as u16,
                Step::Offset(value) => *value = scaled(*value as f64, -65535.0, 65535.0) as i32,
                Step::Cents(_) => {}
            }
        }
        if let PitchEnd::Slide { step, .. } = end {
            *step = signed(*step);
        }
    };
    match &mut patch.pitch {
        Some(Pitch::Table { steps, end }) => table(steps, end),
        Some(Pitch::Chords(chords)) => chords.iter_mut().for_each(|(steps, end)| table(steps, end)),
        Some(Pitch::Swell { growth, .. }) => *growth = signed(*growth),
        None => {}
    }
    if let Some(Modulator::Register(value)) = &mut patch.modulator {
        *value = scaled(*value as f64, 0.0, u16::MAX as f64) as u16;
    }
}

/// A version 1 patch as the nearest version 0 one, for the knobs. Left out, since version
/// 0 has no place for them: the envelope's steps under the gate (its start is kept), a
/// cutoff that moves (a table keeps the step it ends on, or its first if it loops; a
/// sweep its start), a voice that is routed to the filter and sets nothing else, where a
/// pulse swing starts, a pitch step in register units from the note (the note itself
/// here), the modulator, and of an instrument with a table for each chord all but the
/// first, which the plugin plays for every note. [program_of] plays the envelope, the
/// cutoff and those steps.
pub fn as_version0(name: &str, patch: &sid_player::bank::Patch) -> Patch {
    use sid_player::bank::{Filter, Pitch, PitchEnd, PitchStep as Step, Pulse, TableEnd as CutoffEnd};
    let pulse = match patch.pulse {
        None => PulseProg::None,
        Some(Pulse::Fixed(width)) => PulseProg::Const(width),
        Some(Pulse::Sweep { start, step }) => PulseProg::Sweep { start, delta: step },
        Some(Pulse::Wrap { start, step }) => PulseProg::Wrap { start, delta: step },
        Some(Pulse::Swing { low, high, step, .. }) => PulseProg::Pwm { lo: low, hi: high, delta: step.min(i16::MAX as u16) as i16 },
    };
    let pitch = match &patch.pitch {
        None => PitchProg::Steady,
        Some(Pitch::Chords(chords)) if chords.is_empty() => PitchProg::Steady,
        Some(Pitch::Table { .. } | Pitch::Chords(_)) => {
            let (steps, end) = patch.pitch.as_ref().and_then(|pitch| pitch.table(0)).unwrap_or((&[], &PitchEnd::Hold));
            PitchProg::Table {
            steps: steps
                .iter()
                .map(|step| match *step {
                    Step::Cents(cents) => PitchStep::Rel(cents),
                    Step::Offset(_) => PitchStep::Rel(0),
                    Step::Register(value) => PitchStep::Abs(value),
                })
                .collect(),
            end: match *end {
                PitchEnd::Hold => TableEnd::Hold,
                PitchEnd::Loop(from) => TableEnd::Loop(from as usize),
                PitchEnd::Slide { step, frames } => TableEnd::Slide { step, frames },
            },
        }
        }
        Some(Pitch::Swell { delay, low, high, start, depth, growth, frames }) => PitchProg::Swell(Swell { delay: *delay, low: *low, high: *high, start: *start, depth: *depth, growth: *growth, frames: *frames }),
    };
    let filter = patch.filter.as_ref().and_then(|filter| {
        let tone = filter.tone()?;
        let cutoff = match filter {
            Filter::Table { steps, end: CutoffEnd::Hold, .. } => steps.last().copied(),
            _ => filter.cutoff_at(0),
        };
        Some(FilterProg { mode: tone.modes, fc: cutoff.unwrap_or(0), res: tone.resonance })
    });
    Patch {
        name: name.to_string(),
        adsr: patch.envelope.start.word(),
        wave: patch.wave.iter().map(|step| (step.control, step.frames)).collect(),
        wave_loop: patch.wave_loop,
        pulse,
        pitch,
        filter,
        cut: patch.cut.map(|cut| (cut.after, cut.envelope.word())),
    }
}

/// A song's instruments as a version 1 bank, in the song's order, with ids "1", "2" and so
/// on by place. The song is one [on_pal] made: the bank is for the PAL clock, with the
/// song's call rate if that is not a video frame.
pub fn bank_of(song: &sid_player::song::Song) -> sid_player::bank::Bank {
    use sid_player::bank::{Bank, Clock, Slot};
    let patches = song.played().into_iter().zip(&song.patches).enumerate().map(|(place, (patch, old))| Slot { id: Some((place + 1).to_string()), name: bank_name(&old.name), patch: Ok(patch) }).collect();
    Bank { clock: Clock::Pal, rate: Some(song.frame_cycles).filter(|&rate| rate != Clock::Pal.frame_cycles()).map(|rate| rate.clamp(1000, 100_000)), patches, ..Bank::default() }
}

/// A name a version 1 bank can hold: 1 to 64 characters.
fn bank_name(name: &str) -> String {
    let name: String = name.chars().take(64).collect();
    if name.is_empty() {
        "patch".to_string()
    } else {
        name
    }
}

/// One patch of a version 1 bank, a JSON object, with its name: what the lab's editor
/// hands back. The error says which key is wrong.
pub fn patch_of(text: &str) -> Result<(String, sid_player::bank::Patch), String> {
    let value = sid_player::json::parse(text).map_err(|e| e.to_string())?;
    let name = value.get("name").and_then(|name| name.as_str()).unwrap_or("patch").to_string();
    Ok((name, sid_player::bank::Patch::from_json(&value)?))
}

/// The words a bank's comment uses to say how often its tune called the player
/// (`undead-sid`'s export_song and [crate::export] write them; see [bank_rate_comment]).
const RATE_COMMENT: (&str, &str) = ("the tune's player is called every ", " cycles");

/// The comment line a bank carries when its programs do not step once a frame.
pub fn bank_rate_comment(frame_cycles: u32) -> String {
    format!("# {}{frame_cycles}{}, not once a frame: the programs below step at that rate", RATE_COMMENT.0, RATE_COMMENT.1)
}

/// The cycles between two player calls that a bank's comment line states, if it is one.
fn bank_frame_cycles(line: &str) -> Option<u32> {
    let comment = line.trim().strip_prefix('#')?;
    let rest = &comment[comment.find(RATE_COMMENT.0)? + RATE_COMMENT.0.len()..];
    let digits = &rest[..rest.find(RATE_COMMENT.1)?];
    digits.parse().ok().filter(|cycles| (1_000..=100_000).contains(cycles))
}

/// How many subsongs a `.sid` file's header says it has: at least 1, and no more than
/// the 256 the format allows.
pub fn songs(bytes: &[u8]) -> u32 {
    let count = bytes.get(0x0E..0x10).map_or(1, |field| u16::from_be_bytes([field[0], field[1]]) as u32);
    count.clamp(1, 256)
}

/// The subsong a `.sid` file names as the one to start with, 0 the first. A header that
/// names none, or one past the end, gives the first. A file of many subsongs is often a
/// game's, most of them one sound effect each, and the music is where the header says.
pub fn start_song(bytes: &[u8]) -> u32 {
    // Counted from 1, at 0x10.
    let named = bytes.get(0x10..0x12).map_or(0, |field| u16::from_be_bytes([field[0], field[1]]) as u32);
    if (1..=songs(bytes)).contains(&named) && (bytes.starts_with(b"PSID") || bytes.starts_with(b"RSID")) { named - 1 } else { 0 }
}

/// How long Sidplayer music plays, in seconds: to the call where every voice has halted, as
/// the piece itself says (`undead-sid`'s [sid_player::mus_host::length_cycles], which owns
/// how it is worked out). None for a file that is none, for one that meets a command with
/// no rule first, and for one that plays for over half an hour: a length offered as the one
/// to record has to be one a page can hold.
pub fn mus_seconds(bytes: &[u8]) -> Option<f64> {
    if !sid_player::mus_host::looks_like(bytes) {
        return None;
    }
    let clock = sid_player::Video::Ntsc.clock_hz() as u64;
    sid_player::mus_host::length_cycles(bytes).ok().flatten().filter(|&cycles| cycles <= 1800 * clock).map(|cycles| cycles as f64 / clock as f64)
}

/// The header of any file that is a tune: a `.sid` file's own, or what stands for one for
/// Sidplayer music, a `.MUS` file ([sid_player::Tune::header_of], `mus` set). For a
/// `.MUS` file that cannot be played the reason is the player's ("no rule for ..."), not
/// that it is no SID file. Never read text or flags from the bytes at a SID header's
/// places when `mus` is set: take them from here.
pub fn header(bytes: &[u8]) -> Result<sid_player::psid::Psid, String> {
    sid_player::Tune::header_of(bytes).map_err(|error| {
        if !sid_player::mus_host::looks_like(bytes) {
            return error;
        }
        sid_player::mus_host::MusHost::load_as(bytes, sid_player::Video::Ntsc).err().map_or(error, |reason| format!("a Sidplayer music file that cannot be played here: {reason}"))
    })
}

/// The title in a `.sid` file's header, in printable ASCII; empty if there is none.
pub fn title(bytes: &[u8]) -> String {
    let field = bytes.get(0x16..0x36).unwrap_or(&[]);
    let text: String = field.iter().take_while(|byte| **byte != 0).map(|byte| if (0x20..0x7F).contains(byte) { *byte as char } else { '?' }).collect();
    text.trim().to_string()
}

impl Knobs {
    /// The values as a patch sets them: by parameter index, normalized, without the
    /// parameters a patch leaves alone.
    pub fn patch_values(&self) -> Vec<(usize, f64)> {
        (0..COUNT)
            .filter_map(|index| {
                let def = params::def(index)?;
                (!NOT_IN_A_PATCH.contains(&def.id)).then(|| (index, def.to_normalized(self.plain[index])))
            })
            .collect()
    }
}

/// An extracted patch as knob values, and what of it the knobs cannot say.
pub struct Knobs {
    pub plain: [i32; COUNT],
    pub lost: Vec<String>,
}

/// Converts an extracted register program to the knob instrument's parameters, the same
/// on all three voices. Exact for the envelope, a constant pulse width and the filter;
/// approximate for sweeps, vibrato and arpeggios; `lost` lists the rest. Chip model,
/// output level and pitch bend are left at their defaults.
pub fn to_knobs(patch: &Patch) -> Knobs {
    let mut plain = params::default_plain();
    let mut lost = Vec::new();
    let mut set = |id: u32, value: i32| {
        if let Some(index) = params::index_of(id) {
            plain[index] = value;
        }
    };

    // The waveform the note sustains on. Earlier frames of the program have no knob.
    let (control, _) = patch.wave.last().copied().unwrap_or((0x41, 1));
    let waves = control >> 4;
    let waveform = if waves & 4 != 0 { 2 } else if waves & 2 != 0 { 1 } else if waves & 1 != 0 { 0 } else { 3 };
    if waves.count_ones() > 1 {
        lost.push(format!("combined waveform ${control:02X}: one of its waveforms is used"));
    }
    if control & 0x06 != 0 {
        lost.push("ring modulation or hard sync".to_string());
    }
    if patch.wave.len() > 1 {
        let what = if patch.wave_loop.is_some() { "only its last step is kept, held (the rhythm in it is lost)" } else { "only its last step is kept (the attack changes)" };
        lost.push(format!("waveform program of {} steps: {what}", patch.wave.len()));
    }

    let (mut width, mut sweep_rate, mut sweep_depth) = (2048i32, 0i32, 0i32);
    match patch.pulse {
        PulseProg::None => {}
        PulseProg::Const(value) => width = value as i32,
        PulseProg::Sweep { start, delta } | PulseProg::Wrap { start, delta } => {
            // A one-way sweep becomes the rising first quarter of a slow swing with the
            // same slope: 102.4 register steps a second for each rate times depth step.
            width = start as i32;
            sweep_depth = ((start as i32).min(4095 - start as i32) / 128).clamp(1, 15);
            sweep_rate = ((50.0 * delta.unsigned_abs() as f64 / 102.4 / sweep_depth as f64).round() as i32).clamp(1, 15);
            lost.push(format!("one-way pulse sweep of {delta} a frame: approximated by a swing that starts {}", if delta < 0 { "the other way" } else { "the same way" }));
        }
        PulseProg::Pwm { lo, hi, delta } => {
            let span = (hi as i32 - lo as i32).max(1);
            width = (lo as i32 + hi as i32) / 2;
            sweep_depth = ((span as f64 / 2.0 / 128.0).round() as i32).clamp(1, 15);
            sweep_rate = ((50.0 * delta.unsigned_abs() as f64 / (2.0 * span as f64) / 0.2).round() as i32).clamp(1, 15);
        }
    }

    let (mut vibrato_rate, mut vibrato_depth, mut vibrato_delay, mut arp, mut arp_speed) = (0, 0, 0, 0, 2);
    match &patch.pitch {
        PitchProg::Steady => {}
        PitchProg::Vib { depth_st, period_frames } => {
            vibrato_rate = ((50.0 / (*period_frames as f64).max(1.0) / 0.8).round() as i32).clamp(1, 15);
            vibrato_depth = ((*depth_st as f64 * 256.0 / 8.0).round() as i32).clamp(1, 15);
        }
        PitchProg::Arp { offsets, frames_per_step } => (arp, arp_speed) = arp_knobs(offsets, *frames_per_step, &mut lost),
        PitchProg::Drum { total_st, per_frame_st } => {
            lost.push(format!("drum pitch fall of {total_st} semitones at {per_frame_st} a frame: the note stays at pitch"));
        }
        PitchProg::Swell(swell) => {
            // A steady vibrato as wide as this one is half a second into a middle C.
            const MIDDLE_C: f64 = 4455.0;
            let size = swell.depth as f64 / 100.0 + 12.0 * (1.0 + swell.grown_at(25) as f64 / MIDDLE_C).max(0.5).log2();
            let either_side = size.abs() * (swell.high as f64 - swell.low as f64) / 2.0;
            vibrato_rate = ((50.0 / swell.period() as f64 / 0.8).round() as i32).clamp(1, 15);
            vibrato_depth = ((either_side * 256.0 / 8.0).round() as i32).clamp(1, 15);
            // The knob counts in fours of a frame.
            vibrato_delay = ((swell.delay as f64 / 4.0).round() as i32).min(15);
            lost.push("vibrato that grows: a steady one is used".to_string());
        }
        // The extractor writes every other pitch movement as a table. One that is an arpeggio
        // is one for the knobs too; anything else has no knob.
        PitchProg::Table { steps, end } => match table_as_arp(steps, *end) {
            // One note is no arpeggio: a table that stays within a quarter tone of the
            // note rounds to that, and is a vibrato or nothing.
            Some(PitchProgram::Arp { offsets, len, ticks_per_step }) if len > 1 => (arp, arp_speed) = arp_knobs(&offsets[..len as usize], ticks_per_step, &mut lost),
            _ if steps.iter().all(|step| *step == PitchStep::Rel(0)) => {}
            _ => match table_as_vibrato(steps, *end) {
                Some((depth_st, period_frames)) => {
                    vibrato_rate = ((50.0 / period_frames / 0.8).round() as i32).clamp(1, 15);
                    vibrato_depth = ((depth_st * 256.0 / 8.0).round() as i32).clamp(1, 15);
                }
                // A drum's fall, a slide, a fixed-pitch click: no knob does these.
                None => lost.push(format!("pitch table of {} steps that is neither an arpeggio nor a vibrato: the note stays at pitch", steps.len())),
            },
        },
    }

    for voice in 0..3u32 {
        let base = params::VOICE_BASE * (voice + 1);
        set(base + params::V_WAVE, waveform);
        set(base + params::V_WIDTH, width);
        set(base + params::V_ATTACK, (patch.adsr >> 12) as i32);
        set(base + params::V_DECAY, (patch.adsr >> 8 & 15) as i32);
        set(base + params::V_SUSTAIN, (patch.adsr >> 4 & 15) as i32);
        set(base + params::V_RELEASE, (patch.adsr & 15) as i32);
        set(base + params::V_FILTER, patch.filter.is_some() as i32);
    }
    set(params::SWEEP_RATE, sweep_rate);
    set(params::SWEEP_DEPTH, sweep_depth);
    set(params::VIBRATO_RATE, vibrato_rate);
    set(params::VIBRATO_DEPTH, vibrato_depth);
    set(params::VIBRATO_DELAY, vibrato_delay);
    set(params::ARP, arp);
    set(params::ARP_SPEED, arp_speed);
    let FilterProg { mode, fc, res } = patch.filter.clone().unwrap_or(FilterProg { mode: 0, fc: 1024, res: 0 });
    set(params::LOW_PASS, (mode & 0x10 != 0) as i32);
    set(params::BAND_PASS, (mode & 0x20 != 0) as i32);
    set(params::HIGH_PASS, (mode & 0x40 != 0) as i32);
    set(params::CUTOFF, fc as i32);
    set(params::RESONANCE, res as i32);
    Knobs { plain, lost }
}

/// The arpeggio knob and its speed for a chord of semitone offsets.
fn arp_knobs(offsets: &[i8], frames_per_step: u8, lost: &mut Vec<String>) -> (i32, i32) {
    const CHORDS: [(&[i8], i32); 6] = [(&[0, 12], 1), (&[0, 7], 2), (&[0, 4, 7], 3), (&[0, 3, 7], 4), (&[0, 4, 7, 12], 5), (&[0, 3, 7, 12], 6)];
    let speed = (frames_per_step as i32).clamp(1, 16);
    match CHORDS.iter().find(|(chord, _)| *chord == offsets) {
        Some((_, choice)) => (*choice, speed),
        None => {
            lost.push(format!("arpeggio {offsets:?}: not one of the six chords, major used"));
            (3, speed)
        }
    }
}

/// A table that swings around the note for ever, as the vibrato knobs can: the depth
/// either side in semitones and the frames one swing takes.
fn table_as_vibrato(steps: &[PitchStep], end: TableEnd) -> Option<(f64, f64)> {
    let TableEnd::Loop(from) = end else { return None };
    let cycle = steps.get(from..)?;
    if cycle.len() < 3 {
        return None;
    }
    let mut cents = Vec::with_capacity(steps.len());
    for step in steps {
        let PitchStep::Rel(value) = *step else { return None };
        cents.push(value as f64);
    }
    let (low, high) = cents[from..].iter().fold((f64::MAX, f64::MIN), |(low, high), value| (low.min(*value), high.max(*value)));
    let depth = (high - low) / 2.0;
    // Around the note, not beside it; more than the tuning of a frequency table; less
    // than a trill of two notes. What is played once before the swing stays within it.
    let around = (high + low).abs() / 2.0 <= depth.max(1.0);
    let before = cents[..from].iter().all(|value| (low - depth..=high + depth).contains(value));
    // A loop may hold several swings: one for each time it rises through its middle.
    let middle = (high + low) / 2.0;
    let swings = (0..cycle.len()).filter(|at| cents[from + at] <= middle && cents[from + (at + 1) % cycle.len()] > middle).count().max(1);
    (around && before && (5.0..=150.0).contains(&depth)).then_some((depth / 100.0, cycle.len() as f64 / swings as f64))
}

fn table_as_arp(steps: &[PitchStep], end: TableEnd) -> Option<PitchProgram> {
    if end != TableEnd::Loop(0) || steps.is_empty() {
        return None;
    }
    let mut semitones = Vec::with_capacity(steps.len());
    for step in steps {
        let PitchStep::Rel(cents) = *step else { return None };
        // A tune's frequency table puts its notes some cents off; a slide is further off.
        let nearest = (cents as f32 / 100.0).round();
        if (cents as f32 - nearest * 100.0).abs() > 25.0 || nearest.abs() > 127.0 {
            return None;
        }
        semitones.push(nearest as i8);
    }
    let run = (1..=semitones.len()).rev().find(|run| semitones.len() % run == 0 && semitones.chunks(*run).all(|chunk| chunk.iter().all(|note| *note == chunk[0])))?;
    let notes: Vec<i8> = semitones.chunks(run).map(|chunk| chunk[0]).collect();
    if notes.len() > PROGRAM_ARP_STEPS || run > u8::MAX as usize {
        return None;
    }
    let mut offsets = [0i8; PROGRAM_ARP_STEPS];
    offsets[..notes.len()].copy_from_slice(&notes);
    Some(PitchProgram::Arp { offsets, len: notes.len() as u8, ticks_per_step: run as u8 })
}

/// An extracted patch as the instrument's register program: its waveform steps, pulse
/// program and pitch program as the tune played them. Used on top of [to_knobs], which
/// supplies the envelope and filter. Returns what did not fit.
///
/// `frame_cycles` is how often the tune called its player: the program keeps the tune's
/// steps and plays them that often ([program_speed]).
pub fn to_program(patch: &Patch, frame_cycles: u32) -> (Program, Vec<String>) {
    let mut lost = Vec::new();
    let mut wave = [(0x40u8, 1u8); PROGRAM_WAVE_STEPS];
    let steps = patch.wave.len().min(PROGRAM_WAVE_STEPS);
    wave[..steps].copy_from_slice(&patch.wave[..steps]);
    if patch.wave.len() > PROGRAM_WAVE_STEPS {
        lost.push(format!("waveform program of {} steps: the first {PROGRAM_WAVE_STEPS} are kept", patch.wave.len()));
    }
    if patch.wave.iter().any(|(control, _)| control & 0x08 != 0) {
        lost.push("test bit in the waveform program".to_string());
    }
    let pulse = match patch.pulse {
        PulseProg::None => PulseProgram::Knob,
        PulseProg::Const(width) => PulseProgram::Fixed(width),
        PulseProg::Sweep { start, delta } => PulseProgram::Sweep { start, delta },
        PulseProg::Wrap { start, delta } => PulseProgram::Wrap { start, delta },
        PulseProg::Pwm { lo, hi, delta } => PulseProgram::Swing { low: lo, high: hi, delta: delta.unsigned_abs() },
    };
    let pitch = match &patch.pitch {
        PitchProg::Steady => PitchProgram::Steady,
        PitchProg::Arp { offsets, frames_per_step } => {
            let mut notes = [0i8; PROGRAM_ARP_STEPS];
            let len = offsets.len().min(PROGRAM_ARP_STEPS);
            notes[..len].copy_from_slice(&offsets[..len]);
            if offsets.len() > PROGRAM_ARP_STEPS {
                lost.push(format!("arpeggio of {} notes: the first {PROGRAM_ARP_STEPS} are kept", offsets.len()));
            }
            PitchProgram::Arp { offsets: notes, len: len.max(1) as u8, ticks_per_step: (*frames_per_step).max(1) }
        }
        PitchProg::Drum { total_st, per_frame_st } => PitchProgram::Fall { from: (total_st * 256.0).round() as i32, per_tick: (per_frame_st * 256.0).round() as i32 },
        PitchProg::Vib { depth_st, period_frames } => PitchProgram::Vibrato { depth: (depth_st * 256.0).round() as i32, period: (period_frames.round() as u32).max(1) },
        PitchProg::Swell(Swell { delay, low, high, start, depth, growth, frames }) => {
            let depth = (*depth as f64 * 2.56).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
            PitchProgram::Swell { delay: *delay, low: *low, high: *high, start: *start, depth, growth: *growth, ticks: *frames }
        }
        PitchProg::Table { steps: table, end } => {
            let mut all = [sid_instrument::PitchStep::Offset(0); PROGRAM_PITCH_STEPS];
            let len = table.len().clamp(1, PROGRAM_PITCH_STEPS);
            for (to, from) in all.iter_mut().zip(table) {
                *to = match *from {
                    PitchStep::Rel(cents) => sid_instrument::PitchStep::Offset((cents as f64 * 2.56).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16),
                    PitchStep::Abs(register) => sid_instrument::PitchStep::Register(register),
                };
            }
            let end = match *end {
                _ if table.len() > PROGRAM_PITCH_STEPS => {
                    lost.push(format!("pitch table of {} steps: the first {PROGRAM_PITCH_STEPS} are kept", table.len()));
                    sid_instrument::TableEnd::Hold
                }
                TableEnd::Hold => sid_instrument::TableEnd::Hold,
                TableEnd::Loop(from) => sid_instrument::TableEnd::Loop(from.min(len - 1) as u8),
                TableEnd::Slide { step, frames } => sid_instrument::TableEnd::Slide { step, ticks: frames },
            };
            PitchProgram::Table { steps: all, len: len as u8, end }
        }
    };
    // A program whose steps go on after the tune's gate clears the gate itself: the
    // ticks its gated steps last. The first step's count includes the note-on's tick.
    let gated: u32 = patch.wave.iter().take_while(|(control, _)| control & 1 == 1).map(|(_, frames)| (*frames).max(1) as u32).sum();
    let gate_ticks = if gated > 0 && patch.wave.iter().any(|(control, _)| control & 1 == 0) { gated.min(255) as u8 } else { 0 };
    // A loop is only one if all of it is there.
    let wave_loop = patch.wave_loop.filter(|&from| patch.wave.len() <= PROGRAM_WAVE_STEPS && (from as usize) < steps);
    (Program { wave, wave_len: steps.max(1) as u8, wave_loop, pulse, pitch, speed: program_speed(frame_cycles), gate_ticks, cut: patch.cut, ..crate::program::NO_MORE }, lost)
}

/// [to_program], with what the instrument's version 1 patch holds beyond `patch`, if
/// there is one: its envelope steps, its cutoff table (a sweep as the table it makes) and
/// its pitch steps in register units. A program with any of them is saved in format 5.
/// Not played, and named in the list: a voice only routed to the filter (the tune moved
/// the filter with the song, not with the note), the modulator, where a pulse swing
/// starts.
pub fn program_of(patch: &Patch, more: Option<&sid_player::bank::Patch>, frame_cycles: u32) -> (Program, Vec<String>) {
    use sid_instrument::{PROGRAM_CUTOFF_STEPS, PROGRAM_ENVELOPE_STEPS};
    use sid_player::bank::{Filter, Pitch, PitchEnd, PitchStep as Step, Pulse, TableEnd as CutoffEnd};
    let (mut program, mut lost) = to_program(patch, frame_cycles);
    let Some(more) = more else {
        return (program, lost);
    };
    let steps = &more.envelope.steps;
    if steps.len() > PROGRAM_ENVELOPE_STEPS {
        lost.push(format!("envelope table of {} steps: the first {PROGRAM_ENVELOPE_STEPS} are kept", steps.len()));
    }
    for (to, (call, envelope)) in program.envelope.iter_mut().zip(steps) {
        *to = (*call, envelope.word());
    }
    program.envelope_len = steps.len().min(PROGRAM_ENVELOPE_STEPS) as u8;
    match &more.filter {
        None | Some(Filter::Fixed { .. }) => {}
        Some(Filter::Routed) => lost.push("filter moved by the tune, not by the note".to_string()),
        Some(Filter::Table { steps, end, .. }) => {
            let len = steps.len().min(PROGRAM_CUTOFF_STEPS);
            program.cutoff[..len].copy_from_slice(&steps[..len]);
            program.cutoff_len = len as u8;
            program.cutoff_loop = match *end {
                _ if steps.len() > PROGRAM_CUTOFF_STEPS => {
                    lost.push(format!("cutoff table of {} steps: the first {PROGRAM_CUTOFF_STEPS} are kept", steps.len()));
                    None
                }
                CutoffEnd::Loop(from) if (from as usize) < len => Some(from as u8),
                _ => None,
            };
        }
        Some(filter @ (Filter::Sweep { step, .. } | Filter::Wrap { step, .. })) => {
            // Step by step until it stays (a sweep at an end of the range) or is where
            // it began (a wrap).
            let wraps = matches!(filter, Filter::Wrap { .. });
            let at = |age: usize| filter.cutoff_at(age as u32).unwrap_or(0);
            let whole = (1..=PROGRAM_CUTOFF_STEPS).find(|&age| if wraps { at(age) == at(0) } else { at(age) == at(age - 1) });
            let len = whole.unwrap_or(PROGRAM_CUTOFF_STEPS);
            if *step != 0 && whole.is_none() {
                lost.push(format!("cutoff sweep: the first {PROGRAM_CUTOFF_STEPS} steps are kept"));
            }
            for (age, to) in program.cutoff.iter_mut().take(len).enumerate() {
                *to = at(age);
            }
            program.cutoff_len = len as u8;
            program.cutoff_loop = (wraps && whole.is_some()).then_some(0);
        }
    }
    if let Some(Pitch::Chords(chords)) = &more.pitch {
        // No program holds more than one chord, and nothing names a note's (user,
        // 2026-12-23): the first is the patch's own table.
        if chords.len() > 1 {
            lost.push(format!("{} chords: every note plays the first", chords.len()));
        }
    }
    if let Some((steps, end)) = more.pitch.as_ref().and_then(|pitch| pitch.table(0)) {
        // Only a table with such a step is taken from here: any other plays as it did.
        if steps.iter().any(|step| matches!(step, Step::Offset(_))) {
            let mut all = [sid_instrument::PitchStep::Offset(0); PROGRAM_PITCH_STEPS];
            let len = steps.len().clamp(1, PROGRAM_PITCH_STEPS);
            for (to, from) in all.iter_mut().zip(steps) {
                *to = match *from {
                    Step::Cents(cents) => sid_instrument::PitchStep::Offset((cents as f64 * 2.56).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16),
                    Step::Register(register) => sid_instrument::PitchStep::Register(register),
                    Step::Offset(units) => sid_instrument::PitchStep::Units(units.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
                };
            }
            lost.retain(|item| !item.starts_with("pitch table of"));
            let end = match *end {
                _ if steps.len() > PROGRAM_PITCH_STEPS => {
                    lost.push(format!("pitch table of {} steps: the first {PROGRAM_PITCH_STEPS} are kept", steps.len()));
                    sid_instrument::TableEnd::Hold
                }
                PitchEnd::Hold => sid_instrument::TableEnd::Hold,
                PitchEnd::Loop(from) => sid_instrument::TableEnd::Loop((from as usize).min(len - 1) as u8),
                PitchEnd::Slide { step, frames } => sid_instrument::TableEnd::Slide { step, ticks: frames },
            };
            program.pitch = PitchProgram::Table { steps: all, len: len as u8, end };
        }
    }
    if more.modulator.is_some() {
        lost.push("modulator: the voice before is left alone".to_string());
    }
    if matches!(more.pulse, Some(Pulse::Swing { start: Some(_), .. })) {
        lost.push("where the pulse swing starts".to_string());
    }
    (program, lost)
}

#[cfg(test)]
mod retime_tests {
    use super::*;

    #[test]
    fn of_an_instrument_with_several_chords_the_program_has_the_first() {
        let bank = r#"{"sidpatch": 1, "patches": [{"id": "1", "name": "chord-1", "envelope": {"kind": "fixed", "attack": 0, "decay": 8, "sustain": 8, "release": 8}, "wave": [{"control": ["gate", "pulse"]}], "pitch": {"kind": "chords", "chords": [{"steps": [0, 400, 700], "end": {"kind": "loop"}}, {"steps": [0, 300, 700], "end": {"kind": "loop"}}]}}]}"#;
        let more = sid_player::bank::Bank::parse(bank).unwrap().patches[0].played();
        let (program, lost) = program_of(&as_version0("chord-1", &more), Some(&more), sid_player::PAL_FRAME_CYCLES as u32);
        assert!(matches!(program.pitch, PitchProgram::Table { len: 3, .. }), "{:?}", program.pitch);
        // No program holds the others, and it says so.
        assert_eq!((program.chords_len, lost), (0, vec!["2 chords: every note plays the first".to_string()]));
        assert_eq!(crate::program::decode(&crate::program::encode(&program)), Some(program));
    }

    #[test]
    fn a_waveform_loop_and_a_wrapping_pulse_reach_the_program() {
        let bass = patch("patch bass 0998 41,81,41x5@1 wrap:D00:40 steady -");
        let (program, lost) = to_program(&bass, sid_player::PAL_FRAME_CYCLES as u32);
        assert_eq!((program.wave_len, program.wave_loop, program.pulse), (3, Some(1), PulseProgram::Wrap { start: 0xD00, delta: 40 }));
        assert!(lost.is_empty(), "{lost:?}");
        // The knobs have neither, and say so; twice a frame the pulse moves twice as far.
        assert_eq!(to_knobs(&bass).lost.len(), 2);
        let slow = at_frame_rate(&bass, HALF);
        assert_eq!((slow.wave_loop, slow.pulse), (None, PulseProg::Wrap { start: 0xD00, delta: 80 }));
    }

    #[test]
    fn a_vibrato_that_grows_reaches_the_program_and_is_a_steady_one_on_the_knobs() {
        let lead = patch("patch lead 00B9 41 - swell:12:-1:2:3:100:8.5:40 -");
        let (program, lost) = to_program(&lead, HALF);
        assert_eq!(program.pitch, PitchProgram::Swell { delay: 12, low: -1, high: 2, start: 3, depth: 256, growth: 136, ticks: 40 });
        assert!(lost.is_empty(), "{lost:?}");
        let knobs = to_knobs(&lead);
        let knob = |id: u32| knobs.plain[params::index_of(id).unwrap()];
        assert_eq!((knob(params::VIBRATO_RATE), knob(params::VIBRATO_DEPTH), knob(params::VIBRATO_DELAY), knobs.lost.len()), (10, 15, 3, 1));
        // Four calls a frame: a quarter of the counts, each four times the size, in a quarter of the frames.
        let PitchProg::Swell(slow) = at_frame_rate(&patch("patch lead 00B9 41 - swell:8:-4:4:4:10:2:40 -"), HALF / 2).pitch else { panic!() };
        assert_eq!(slow, Swell { delay: 2, low: -1, high: 1, start: 1, depth: 40, growth: 512, frames: 10 });
    }

    const HALF: u32 = sid_player::PAL_FRAME_CYCLES as u32 / 2;

    #[test]
    fn an_ntsc_song_is_made_one_for_the_pal_chip() {
        use sid_player::song::{Song, SongNote};
        let patches = vec![patch("patch a 0A0A 41 - steady -")];
        let pal = Song { clock_hz: sid_core::PAL_CLOCK_HZ, frame_cycles: 19_656, duration_cycles: 985_248, chips: 1, programs: Vec::new(), filter: Vec::new(), patches: patches.clone(), notes: Vec::new() };
        assert_eq!(on_pal(pal.clone()), pal);

        let mut slide = patches[0].clone();
        slide.pitch = PitchProg::Table { steps: vec![PitchStep::Abs(10_000), PitchStep::Rel(-300)], end: TableEnd::Slide { step: -100, frames: 7 } };
        let mut swell = patches[0].clone();
        swell.pitch = PitchProg::Swell(Swell { delay: 2, low: -2, high: 2, start: 1, depth: 30, growth: 1000, frames: 9 });
        let note = SongNote { start_cycle: 1_022_727, end_cycle: 2 * 1_022_727, voice: 0, chip: 0, root: Some(60), tuning_cents: 3, patch: Some(0), tied: false, restarts: false, restruck: false, chord: 0 };
        let song = on_pal(Song { clock_hz: sid_core::NTSC_CLOCK_HZ, frame_cycles: 17_095, duration_cycles: 3 * 1_022_727, chips: 1, programs: Vec::new(), filter: Vec::new(), patches: vec![slide, swell], notes: vec![note.clone()] });
        // A second is a second, and a step lasts as long as it did.
        assert_eq!((song.clock_hz, song.frame_cycles, song.duration_cycles), (985_248, 16_469, 3 * 985_248));
        assert_eq!(song.notes, [SongNote { start_cycle: 985_248, end_cycle: 2 * 985_248, ..note }]);
        // Register values are larger on the slower clock, for the same pitch; cents and counts are as they were.
        assert_eq!(song.patches[0].pitch, PitchProg::Table { steps: vec![PitchStep::Abs(10_380), PitchStep::Rel(-300)], end: TableEnd::Slide { step: -104, frames: 7 } });
        assert_eq!(song.patches[1].pitch, PitchProg::Swell(Swell { delay: 2, low: -2, high: 2, start: 1, depth: 30, growth: 1038, frames: 9 }));
        assert_eq!(program_speed(song.frame_cycles), 306);
    }

    fn patch(line: &str) -> Patch {
        Patch::parse_line(line).unwrap().unwrap()
    }

    #[test]
    fn a_tune_called_once_a_frame_is_left_alone() {
        let p = patch("patch a 0A0A 81,41x3,11 sweep:800:10 arp:0,12@2 -");
        assert_eq!(at_frame_rate(&p, sid_player::PAL_FRAME_CYCLES as u32), p);
        // A timer of its own, not a whole number of calls a frame: as it is.
        assert_eq!(calls_per_frame(15_000), 1);
        assert_eq!((calls_per_frame(HALF), calls_per_frame(HALF / 2), calls_per_frame(40_000)), (2, 4, 1));
    }

    #[test]
    fn programs_called_twice_a_frame_play_at_the_same_speed() {
        let fast = at_frame_rate(&patch("patch a 0A0A 81x2,41x4,11 sweep:800:10 arp:0,12@2 -"), HALF);
        assert_eq!(fast.wave, vec![(0x81, 1), (0x41, 2), (0x11, 1)]);
        assert_eq!(fast.pulse, PulseProg::Sweep { start: 0x800, delta: 20 });
        assert_eq!(fast.pitch, PitchProg::Table { steps: vec![PitchStep::Rel(0), PitchStep::Rel(1200)], end: TableEnd::Loop(0) });
    }

    #[test]
    fn what_falls_between_frames_is_missed_but_the_sustain_is_kept() {
        // A click one call long after the first call, and a last step no frame begins on.
        let fast = at_frame_rate(&patch("patch a 0A0A 41,81,41,21 - steady -"), HALF);
        assert_eq!(fast.wave, vec![(0x41, 2), (0x21, 1)]);
        // An arpeggio of one call a note, two calls a frame: every other note, looping.
        let arp = at_frame_rate(&patch("patch a 0A0A 41 - arp:0,4,7@1 -"), HALF);
        let rel = |semitones: i16| PitchStep::Rel(semitones * 100);
        assert_eq!(arp.pitch, PitchProg::Table { steps: vec![rel(0), rel(7), rel(4)], end: TableEnd::Loop(0) });
    }

    #[test]
    fn a_bank_says_how_often_its_tune_called_the_player() {
        assert_eq!(bank_frame_cycles(&bank_rate_comment(HALF)), Some(HALF));
        assert_eq!(bank_frame_cycles("# sidpatch v0: the instruments of a tune"), None);
        assert_eq!(bank_frame_cycles("patch a 0A0A 41 - steady -"), None);
        let text = format!("{}\npatch a 0A0A 81x2,41 sweep:800:10 steady -\n", bank_rate_comment(HALF));
        // The bank's patches are kept as the tune had them; the rate goes with them.
        let found = bank(text.as_bytes()).unwrap();
        assert_eq!((found.frame_cycles, found.patches[0].0.pulse.clone()), (HALF, PulseProg::Sweep { start: 0x800, delta: 10 }));
        // The program plays the tune's steps twice as often; the knobs get them re-timed.
        assert_eq!(found.program(0).0.speed, 2 * PROGRAM_SPEED_ONE);
        assert_eq!(found.program(0).0.wave[0], (0x81, 2));
        assert_eq!(bank(b"patch a 0A0A 41 - steady -").unwrap().program(0).0.speed, PROGRAM_SPEED_ONE);
    }

    #[test]
    fn a_rate_that_is_no_whole_number_of_calls_a_frame_is_followed_too() {
        // Three calls every two frames: a note of three calls lasts two frames.
        let cycles = sid_player::PAL_FRAME_CYCLES as u32 * 2 / 3;
        let text = format!("{}\npatch a 0A0A 81x3,41 sweep:800:10 tab:loop:0,0,0,12,12,12 -\n", bank_rate_comment(cycles));
        let found = bank(text.as_bytes()).unwrap();
        assert_eq!((calls_per_frame(cycles), found.program(0).0.speed), (1, 384));
        // The program is the tune's; the knobs get two frames a note and a faster sweep.
        assert_eq!(found.program(0).0.wave[0], (0x81, 3));
        let slower = at_frame_rate(&found.patches[0].0, cycles);
        assert_eq!((slower.wave.clone(), slower.pulse.clone()), (vec![(0x81, 2), (0x41, 1)], PulseProg::Sweep { start: 0x800, delta: 15 }));
        let knobs = found.knobs(0).plain;
        assert_eq!((knobs[params::index_of(params::ARP).unwrap()], knobs[params::index_of(params::ARP_SPEED).unwrap()]), (1, 2));
        // Slower than the frame: every step lasts longer.
        let slow = at_frame_rate(&patch("patch a 0A0A 41 - tab:hold:12,0 -"), sid_player::PAL_FRAME_CYCLES as u32 * 2);
        assert_eq!(slow.pitch, PitchProg::Table { steps: vec![PitchStep::Rel(1200), PitchStep::Rel(1200), PitchStep::Rel(0), PitchStep::Rel(0)], end: TableEnd::Hold });
        // Within two percent of a frame it is a frame.
        let near = patch("patch a 0A0A 41 sweep:800:10 steady -");
        assert_eq!(at_frame_rate(&near, sid_player::PAL_FRAME_CYCLES as u32 + 100), near);
    }

    #[test]
    fn a_table_becomes_the_knob_that_can_do_it() {
        let knob = |line: &str, id: u32| to_knobs(&patch(line)).plain[params::index_of(id).unwrap()];
        // An arpeggio, a vibrato of a fifth of a semitone every eight frames, a drum.
        assert_eq!(knob("patch a 0A0A 41 - tab:loop:0,0,12,12 -", params::ARP), 1);
        assert_eq!(knob("patch a 0A0A 41 - tab:loop:0,0,12,12 -", params::ARP_SPEED), 2);
        let vibrato = "patch a 0A0A 41 - tab:loop:0,0.1,0.2,0.1,0,-0.1,-0.2,-0.1 -";
        assert_eq!((knob(vibrato, params::VIBRATO_RATE), knob(vibrato, params::VIBRATO_DEPTH), knob(vibrato, params::ARP)), (8, 6, 0));
        // Two swings in one loop are a vibrato twice as fast.
        let twice = "patch a 0A0A 41 - tab:loop:0,0.2,0,-0.2,0,0.2,0,-0.2 -";
        assert_eq!((knob(vibrato, params::VIBRATO_RATE), knob(twice, params::VIBRATO_RATE)), (8, 15));
        // The same swing an octave of cents smaller is still a vibrato, not a chord.
        let shallow = "patch a 0A0A 41 - tab:loop:0,0.06,0.12,0.06,0,-0.06,-0.12,-0.06 -";
        assert_eq!((knob(shallow, params::ARP), knob(shallow, params::VIBRATO_DEPTH) > 0), (0, true));
        assert_eq!((knob("patch a 0A0A 41 - tab:loop:0,0,0 -", params::ARP), to_knobs(&patch("patch a 0A0A 41 - tab:loop:0,0,0 -")).lost.len()), (0, 0));
        let drum = "patch a 0A0A 41 - tab:hold:24,12,6,0 -";
        assert_eq!((knob(drum, params::VIBRATO_DEPTH), knob(drum, params::ARP)), (0, 0));
        assert!(to_knobs(&patch(drum)).lost.iter().any(|lost| lost.contains("pitch table")));
        assert_eq!((program_speed(HALF), program_speed(sid_player::PAL_FRAME_CYCLES as u32), program_speed(1), program_speed(u32::MAX)), (512, 256, 4096, 16));
    }
}
