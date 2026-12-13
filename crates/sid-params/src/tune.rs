//! Instruments taken from a tune, as knob patches.
//!
//! `sid-player` runs a `.sid` file and clusters the per-note register programs it sees
//! into patches. [to_knobs] converts one to this instrument's parameters, so it shows on
//! the panel and every knob works, at the price of what knobs cannot say (measured in
//! "Tune-extracted patches", agent_docs/plan.md).
//!
//! Never write what this extracts into the repository, and never bundle it: it is derived
//! from the tune. A user's own project may hold it, as any parameter values.
//!
//! Not for the audio thread: extraction runs the tune's 6502 code and allocates.

use sid_instrument::{PitchProgram, Program, PulseProgram, PROGRAM_ARP_STEPS, PROGRAM_WAVE_STEPS};
use sid_player::patch::{FilterProg, Patch, PitchProg, PulseProg};

use crate::params::{self, COUNT};

/// How much of the tune the extractor listens to, and how many patches it returns.
const EXTRACT_SECONDS: f64 = 60.0;
const MAX_PATCHES: usize = 9;

/// Parameters a patch from a tune leaves alone, as the factory patches do.
pub const NOT_IN_A_PATCH: [u32; 4] = [params::MODEL, params::LEVEL, params::BEND_RANGE, params::PITCH_BEND];

/// The instruments of a `.sid` file's subsong (0 is the first), most used first, each
/// with the number of notes that used it.
pub fn extract(bytes: &[u8], subsong: u32) -> Result<Vec<(Patch, usize)>, String> {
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

    pub fn finish(self) -> Result<Vec<(Patch, usize)>, String> {
        let ranked = self.0.finish()?;
        if ranked.is_empty() {
            return Err(format!("no instrument found in the first {EXTRACT_SECONDS} s"));
        }
        Ok(ranked)
    }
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
        lost.push(format!("waveform program of {} steps: only its last step is kept (the attack changes)", patch.wave.len()));
    }

    let (mut width, mut sweep_rate, mut sweep_depth) = (2048i32, 0i32, 0i32);
    match patch.pulse {
        PulseProg::None => {}
        PulseProg::Const(value) => width = value as i32,
        PulseProg::Sweep { start, delta } => {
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

    let (mut vibrato_rate, mut vibrato_depth, mut arp, mut arp_speed) = (0, 0, 0, 2);
    match &patch.pitch {
        PitchProg::Steady => {}
        PitchProg::Vib { depth_st, period_frames } => {
            vibrato_rate = ((50.0 / (*period_frames as f64).max(1.0) / 0.8).round() as i32).clamp(1, 15);
            vibrato_depth = ((*depth_st as f64 * 256.0 / 8.0).round() as i32).clamp(1, 15);
        }
        PitchProg::Arp { offsets, frames_per_step } => {
            const CHORDS: [(&[i8], i32); 6] = [(&[0, 12], 1), (&[0, 7], 2), (&[0, 4, 7], 3), (&[0, 3, 7], 4), (&[0, 4, 7, 12], 5), (&[0, 3, 7, 12], 6)];
            arp_speed = (*frames_per_step as i32).clamp(1, 16);
            match CHORDS.iter().find(|(chord, _)| *chord == offsets.as_slice()) {
                Some((_, choice)) => arp = *choice,
                None => {
                    arp = 3;
                    lost.push(format!("arpeggio {offsets:?}: not one of the six chords, major used"));
                }
            }
        }
        PitchProg::Drum { total_st, per_frame_st } => {
            lost.push(format!("drum pitch fall of {total_st} semitones at {per_frame_st} a frame: the note stays at pitch"));
        }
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
    set(params::VIBRATO_DELAY, 0);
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

/// An extracted patch as the instrument's register program: its waveform steps, pulse
/// program and pitch program as the tune played them. Used on top of [to_knobs], which
/// supplies the envelope and filter. Returns what did not fit.
pub fn to_program(patch: &Patch) -> (Program, Vec<String>) {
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
    };
    (Program { wave, wave_len: steps.max(1) as u8, pulse, pitch }, lost)
}
