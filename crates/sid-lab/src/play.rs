//! A chip on the audio thread that plays a recording from any point.

use std::collections::VecDeque;

use sid_core::analog::OutputPath;
use sid_core::runner::resync_settle_samples;
use sid_core::{ChipModel, SidRunner, PAL_CLOCK_HZ};

/// The most samples one [Chip::render] gives.
pub const BLOCK: usize = 2048;
/// Writes that may wait in the chip's queue without allocating. The worklet hands over
/// those of one block at a time.
const QUEUE: usize = 1 << 16;
/// The same for the changes of which voices are muted.
const MUTES: usize = 1 << 12;

pub fn model(mos8580: i32) -> ChipModel {
    if mos8580 != 0 {
        ChipModel::Mos8580
    } else {
        ChipModel::Mos6581
    }
}

/// A chip as a tune finds it: the host has turned the volume on, long enough ago that
/// it is no thump at the start. As `sid_player::stream::TuneStream` begins.
pub fn settled(model: ChipModel, rate: u32, clock: u32) -> SidRunner {
    let mut runner = SidRunner::with_clock(model, rate, clock);
    runner.start_settled(sid_player::PSID_DEFAULT_VOLUME);
    runner
}

pub struct Chip {
    runner: SidRunner,
    path: OutputPath,
    rate: u32,
    clock: u32,
    /// The recording's cycle at the runner's cycle 0.
    base: u64,
    /// A chip just switched on, 6581 and 8580: restoring one does not allocate, making a
    /// runner would.
    blank: [Vec<u8>; 2],
    /// Which voices are left out of the mix from a cycle on, in order.
    mutes: VecDeque<(u64, u8)>,
    out: Vec<f32>,
}

impl Chip {
    pub fn new(rate: u32) -> Chip {
        let rate = rate.clamp(8_000, 192_000);
        let mut runner = settled(ChipModel::Mos6581, rate, PAL_CLOCK_HZ);
        runner.reserve_events(QUEUE);
        let blank = [ChipModel::Mos6581, ChipModel::Mos8580].map(|model| settled(model, rate, PAL_CLOCK_HZ).snapshot());
        Chip { runner, path: OutputPath::c64(rate as f64), rate, clock: PAL_CLOCK_HZ, base: 0, blank, mutes: VecDeque::with_capacity(MUTES), out: vec![0.0; BLOCK] }
    }

    /// Plays a recording made on a machine with another clock from here on. Allocates: never
    /// from the render call.
    pub fn set_clock(&mut self, clock: u32) {
        if clock == self.clock {
            return;
        }
        self.clock = clock;
        self.runner = settled(ChipModel::Mos6581, self.rate, clock);
        self.runner.reserve_events(QUEUE);
        self.blank = [ChipModel::Mos6581, ChipModel::Mos8580].map(|model| settled(model, self.rate, clock).snapshot());
        self.path = OutputPath::c64(self.rate as f64);
        self.base = 0;
        self.mutes.clear();
    }

    pub fn settle(&self) -> u32 {
        resync_settle_samples(self.rate) as u32
    }

    pub fn restore(&mut self, state: &[u8]) -> bool {
        self.base = 0;
        self.mutes.clear();
        self.path = OutputPath::c64(self.rate as f64);
        self.runner.restore(state).is_ok()
    }

    pub fn fresh(&mut self, model: ChipModel, cycle: u64) {
        // A blank state is always one; the result only says so.
        let _ = self.runner.restore(&self.blank[(model == ChipModel::Mos8580) as usize]);
        self.path = OutputPath::c64(self.rate as f64);
        self.base = cycle;
        self.mutes.clear();
    }

    /// Leaves voices out of the mix from a cycle on, bit 0 for voice 1. Given in order, and
    /// anew after [Chip::restore] and [Chip::fresh]: the chip keeps what it last had.
    pub fn mute(&mut self, cycle: u64, voices: u8) {
        if self.mutes.len() < MUTES {
            self.mutes.push_back((cycle.saturating_sub(self.base), voices));
        }
    }

    pub fn write(&mut self, cycle: u64, register: u8, value: u8) {
        self.runner.enqueue(cycle.saturating_sub(self.base), register, value);
    }

    pub fn cycle(&self) -> u64 {
        self.base + self.runner.cycle()
    }

    pub fn render(&mut self, count: usize, fade: i32) -> &[f32] {
        let count = count.min(BLOCK);
        let out = &mut self.out[..count];
        // In stretches that end where a voice is muted or heard again, to the sample.
        let mut done = 0;
        while done < count {
            while let Some(&(_, voices)) = self.mutes.front().filter(|(cycle, _)| *cycle <= self.runner.cycle()) {
                self.runner.set_muted(voices);
                self.mutes.pop_front();
            }
            let left = count - done;
            let length = self.mutes.front().map_or(left, |&(cycle, _)| {
                let samples = (cycle - self.runner.cycle()) * self.rate as u64 / self.clock as u64;
                (samples as usize).clamp(1, left)
            });
            self.runner.process(&mut out[done..done + length]);
            done += length;
        }
        self.path.process_buf(out);
        if fade != 0 {
            let step = 1.0 / count.max(1) as f32;
            for (index, sample) in out.iter_mut().enumerate() {
                let gain = index as f32 * step;
                *sample *= if fade > 0 { gain } else { 1.0 - gain };
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{States, INTERVAL};
    use crate::trace::Recorder;

    /// Written for this project, and in the repository for the page's demo.
    const TUNE: &[u8] = include_bytes!("../../../docs/demo/clean_room.sid");
    const RATE: u32 = 48_000;

    fn recording(seconds: f64) -> (Vec<u32>, u64) {
        let (mut recorder, _) = Recorder::new(TUNE, 0, seconds).unwrap();
        recorder.step(u32::MAX);
        (recorder.writes.clone(), recorder.end())
    }

    fn feed(chip: &mut Chip, writes: &[u32], from: u64) {
        for write in writes.chunks_exact(2).filter(|write| write[0] as u64 >= from) {
            chip.write(write[0] as u64, write[1] as u8, (write[1] >> 8) as u8);
        }
    }

    #[test]
    fn a_recording_sounds_as_the_tune_does() {
        let (writes, _) = recording(3.0);
        let mut chip = Chip::new(RATE);
        chip.fresh(ChipModel::Mos6581, 0);
        feed(&mut chip, &writes, 0);
        let mut stream = sid_player::stream::TuneStream::new(TUNE, Some(0), ChipModel::Mos6581, RATE).unwrap();
        for _ in 0..2 * RATE as usize / BLOCK {
            let mut tune = [0.0; BLOCK];
            stream.render(&mut tune, &mut Vec::new()).unwrap();
            assert_eq!(chip.render(BLOCK, 0), tune);
        }
    }

    #[test]
    fn muting_starts_and_ends_at_its_cycle() {
        let (writes, _) = recording(3.0);
        let (from, to) = (PAL_CLOCK_HZ as u64, 2 * PAL_CLOCK_HZ as u64);
        let render = |mutes: &[(u64, u8)]| {
            let mut chip = Chip::new(RATE);
            chip.fresh(ChipModel::Mos8580, 0);
            feed(&mut chip, &writes, 0);
            mutes.iter().for_each(|&(cycle, voices)| chip.mute(cycle, voices));
            (0..60).flat_map(|_| chip.render(BLOCK, 0).to_vec()).collect::<Vec<f32>>()
        };
        let (heard, muted) = (render(&[]), render(&[(0, 0), (from, 7), (to, 0)]));
        let second = RATE as usize;
        assert_eq!(heard[..second], muted[..second]);
        let peak = |part: &[f32]| part.iter().fold(0.0f32, |most, sample| most.max(sample.abs()));
        // What is left is the coupling capacitors' way back to rest.
        assert!(peak(&muted[second * 3 / 2..second * 2 - 100]) < 0.02);
        assert!(peak(&heard[second * 3 / 2..second * 2 - 100]) > 0.1);
        assert!(peak(&muted[second * 2 + 4_800..]) > 0.1);
    }

    #[test]
    fn a_jump_continues_as_if_played_from_the_start() {
        let (writes, end) = recording(3.0);
        for model in [ChipModel::Mos6581, ChipModel::Mos8580] {
            let bytes: Vec<u8> = writes.iter().flat_map(|word| word.to_le_bytes()).collect();
            let mut states = States::new(model, PAL_CLOCK_HZ);
            states.run(&bytes, end);
            let at = 15;
            let mut jumped = Chip::new(RATE);
            assert!(jumped.restore(&states.blobs[at * states.size..][..states.size]));
            feed(&mut jumped, &writes, at as u64 * INTERVAL);
            let mut played = Chip::new(RATE);
            played.fresh(model, 0);
            feed(&mut played, &writes, 0);
            // Up to the first sample after the state, then past what the resampler holds.
            let mut skip = at * INTERVAL as usize * RATE as usize / sid_core::PAL_CLOCK_HZ as usize;
            while skip > 0 {
                let count = skip.min(BLOCK);
                played.render(count, 0);
                skip -= count;
            }
            let settle = played.settle() as usize;
            played.render(settle, 0);
            jumped.render(settle, 0);
            assert_eq!(jumped.cycle(), played.cycle());
            for _ in 0..8 {
                let expected = played.render(BLOCK, 0).to_vec();
                let worst = jumped.render(BLOCK, 0).iter().zip(&expected).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                assert!(worst < 1e-6, "{model:?}: off by {worst}");
            }
        }
    }
}
