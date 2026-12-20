//! What the page draws of the chip's inside: a few milliseconds of each voice and of the
//! filter at any point of a recording, and the filter's curve.

use sid_core::filter::FilterParams;
use sid_core::{ChipModel, SidRunner};

/// Any rate: no sample is rendered here.
const RATE: u32 = 48_000;
/// Values at each point of [Scope::levels].
pub const TRACES: usize = 4;
/// The curve's ends, in Hz, and its floor, in dB.
const LOW: f64 = 20.0;
const HIGH: f64 = 20_000.0;
const FLOOR: f64 = -90.0;

pub struct Scope {
    runner: SidRunner,
    /// Voice 1, 2 and 3, one voice's full swing being -1 to 1, then the filter's output on
    /// the same scale, for each point.
    pub levels: Vec<f32>,
    pub curve: Vec<f32>,
}

impl Scope {
    pub fn new(clock: u32) -> Scope {
        Scope { runner: SidRunner::with_clock(ChipModel::Mos6581, RATE, clock), levels: Vec::new(), curve: Vec::new() }
    }

    /// From a saved state and the writes since, as the recorder's words: `count` points from
    /// cycle `from`, `step` cycles apart. `muted` voices are kept from the filter but shown.
    pub fn run(&mut self, state: &[u8], writes: &[u8], from: u64, step: u64, count: usize, muted: u8) -> bool {
        self.levels.clear();
        self.runner.set_muted(muted);
        if self.runner.restore(state).is_err() {
            return false;
        }
        for write in writes.chunks_exact(8) {
            let cycle = u32::from_le_bytes([write[0], write[1], write[2], write[3]]);
            self.runner.enqueue(cycle as u64, write[4], write[5]);
        }
        for point in 0..count as u64 {
            self.runner.advance_to_cycle(from + point * step);
            let chip = self.runner.sid();
            self.levels.extend([chip.voice_output(0), chip.voice_output(1), chip.voice_output(2), chip.filter_output()]);
        }
        true
    }

    /// The lab keyboard's chip, which the page knows only by its registers and envelope levels
    /// (it plays in the front page's synth): a chip of `model` is given those registers, each
    /// voice's gate on and its envelope held at the level it has (no attack, decay or release,
    /// that level as the sustain, to the nearest of its sixteen steps), and `count` points
    /// `step` cycles apart are taken once that has settled. The wave, its pulse width and the
    /// filter are the keyboard's; the level is the nearest step.
    pub fn run_held(&mut self, model: ChipModel, clock: u32, registers: &[u8], envelopes: &[u8], step: u64, count: usize) {
        /// Long enough for the quickest attack and decay to reach the sustain: 2 ms and 6 ms.
        const SETTLE: u64 = 20_000;
        let mut runner = SidRunner::with_clock(model, RATE, clock);
        self.levels.clear();
        for (register, value) in registers.iter().enumerate().take(25) {
            let voice = register / 7;
            let value = match register % 7 {
                _ if register >= 21 => *value,
                4 => *value | 1,
                5 => 0,
                6 => ((envelopes.get(voice).copied().unwrap_or(0) as u32 * 15 + 127) / 255) as u8 * 16,
                _ => *value,
            };
            runner.enqueue(0, register as u8, value);
        }
        for point in 0..count as u64 {
            runner.advance_to_cycle(SETTLE + point * step);
            let chip = runner.sid();
            self.levels.extend([chip.voice_output(0), chip.voice_output(1), chip.voice_output(2), chip.filter_output()]);
        }
    }

    /// The filter's gain in dB at `count` frequencies from 20 Hz to 20 kHz, evenly spaced
    /// to the ear.
    pub fn draw_curve(&mut self, model: ChipModel, cutoff: u16, resonance: u8, mode: u8, count: usize) {
        let params = params(model);
        self.curve.clear();
        self.curve.extend((0..count).map(|index| {
            let hz = LOW * (HIGH / LOW).powf(index as f64 / (count - 1).max(1) as f64);
            (20.0 * params.response(cutoff, resonance, mode, hz).log10()).max(FLOOR) as f32
        }));
    }
}

pub fn params(model: ChipModel) -> FilterParams {
    match model {
        ChipModel::Mos6581 => FilterParams::mos6581(),
        ChipModel::Mos8580 => FilterParams::mos8580(),
    }
}
