//! A tune's own code on a chip that can be changed while it plays: what the panel's PLAY
//! button plays. As `sid_player::stream::TuneStream`, which keeps the chip it began with.
//! Never on the audio thread: it allocates.

use std::collections::VecDeque;

use sid_core::analog::OutputPath;
use sid_core::{ChipModel, SidRunner};
use sid_player::Tune;

/// How far the tune's code runs ahead of the samples, in cycles. A write has to be queued
/// before the chip reaches it, and [FADE_PER_SECOND] needs that much of the old chip's.
const LOOKAHEAD: u64 = 16_384;
/// A chip that comes in plays the last second silently first, so that its envelopes are
/// where the tune has them: exact for every note that began within it, and for a longer
/// one if it had reached its sustain level.
const WARM_SECONDS: u64 = 1;
/// The fade from one chip to the other takes one part of a second in so many: 8 ms.
const FADE_PER_SECOND: u64 = 125;
const REGISTERS: usize = 25;

/// A chip as a tune finds it: the volume the host turned on is no thump at the start.
/// As `sid_player::stream::TuneStream` begins.
fn settled(model: ChipModel, rate: u32, clock: u32) -> SidRunner {
    let mut runner = SidRunner::with_clock(model, rate, clock);
    runner.start_settled(sid_player::PSID_DEFAULT_VOLUME);
    runner
}

/// A tune's second or third chip: its runner, and what [TunePlayer::set_model] needs to
/// bring another one in, as the first chip has it.
struct Extra {
    runner: SidRunner,
    recent: VecDeque<(u64, u8, u8)>,
    before: [u8; REGISTERS],
}

/// A chip of another model, brought to where the tune is: the registers as they were at
/// cycle `from`, then the writes since.
fn taken_over(model: ChipModel, rate: u32, clock: u32, before: &[u8; REGISTERS], recent: &VecDeque<(u64, u8, u8)>, from: u64) -> SidRunner {
    let mut runner = SidRunner::with_clock(model, rate, clock);
    let mut held = *before;
    let since = recent.iter().position(|(cycle, ..)| *cycle >= from).unwrap_or(recent.len());
    recent.iter().take(since).filter(|(_, register, _)| (*register as usize) < REGISTERS).for_each(|(_, register, value)| held[*register as usize] = *value);
    for (register, value) in held.iter().enumerate() {
        runner.enqueue(0, register as u8, *value);
    }
    for (cycle, register, value) in recent.iter().skip(since) {
        runner.enqueue(cycle - from, *register, *value);
    }
    runner
}

/// Drops the writes before `old` from `recent` into `before`.
fn forget(recent: &mut VecDeque<(u64, u8, u8)>, before: &mut [u8; REGISTERS], old: u64) {
    while recent.front().is_some_and(|(cycle, ..)| *cycle < old) {
        if let Some((_, register, value)) = recent.pop_front() {
            if let Some(held) = before.get_mut(register as usize) {
                *held = value;
            }
        }
    }
}

pub struct TunePlayer {
    tune: Tune,
    runner: SidRunner,
    /// The chips of a tune written for two or three, all of the model chosen, summed with
    /// the first as `sid_player::stream::TuneStream` sums them.
    extra: Vec<Extra>,
    scratch: Vec<f32>,
    path: OutputPath,
    model: ChipModel,
    rate: u64,
    /// The clock of the machine the tune's header names: tune and chip both run on it.
    clock: u32,
    /// Samples rendered, and how many of them were before the runner's cycle 0.
    samples: u64,
    base: u64,
    /// The writes since a second ago, up to as far as the code has run, and what the
    /// registers held before them.
    recent: VecDeque<(u64, u8, u8)>,
    before: [u8; REGISTERS],
    /// The registers after each call of the tune's code that is not heard yet.
    calls: VecDeque<(u64, [u8; REGISTERS])>,
    /// As far as the code has run, and as heard.
    written: [u8; REGISTERS],
    heard: [u8; REGISTERS],
    /// What the chip that was left still plays, newest last, and how long it was.
    tail: VecDeque<f32>,
    tail_length: usize,
    stopped: Option<String>,
}

impl TunePlayer {
    /// `subsong` 0 is the first.
    pub fn new(bytes: &[u8], subsong: u32, model: ChipModel, rate: u32) -> Result<TunePlayer, String> {
        if !(8_000..=192_000).contains(&rate) {
            return Err(format!("unsupported sample rate {rate}"));
        }
        let head = sid_player::psid::Psid::parse_any(bytes)?;
        let video = head.video;
        Ok(TunePlayer {
            tune: Tune::load_as(bytes, subsong, video)?,
            runner: settled(model, rate, video.clock_hz()),
            extra: head.extra_sids.iter().map(|_| Extra { runner: settled(model, rate, video.clock_hz()), recent: VecDeque::new(), before: [0; REGISTERS] }).collect(),
            scratch: Vec::new(),
            clock: video.clock_hz(),
            path: OutputPath::c64(rate as f64),
            model,
            rate: rate as u64,
            samples: 0,
            base: 0,
            recent: VecDeque::new(),
            before: [0; REGISTERS],
            calls: VecDeque::new(),
            written: [0; REGISTERS],
            heard: [0; REGISTERS],
            tail: VecDeque::new(),
            tail_length: 0,
            stopped: None,
        })
    }

    pub fn model(&self) -> ChipModel {
        self.model
    }

    /// The registers as the tune has them at the last sample rendered.
    pub fn registers(&self) -> [u8; REGISTERS] {
        self.heard
    }

    pub fn envelopes(&self) -> [u8; 3] {
        std::array::from_fn(|voice| self.runner.sid().envelope(voice))
    }

    fn cycle_at(&self, samples: u64) -> u64 {
        samples * self.clock as u64 / self.rate
    }

    /// Goes on with the tune on another chip, from the next sample on. A tune's other chips
    /// change with it.
    pub fn set_model(&mut self, model: ChipModel) {
        if model == self.model {
            return;
        }
        self.model = model;
        let warm = self.samples.min(WARM_SECONDS * self.rate);
        if self.samples > 0 && self.stopped.is_none() {
            self.tail_length = (self.rate / FADE_PER_SECOND) as usize;
            let mut tail = vec![0.0; self.tail_length];
            self.mix(&mut tail);
            self.tail = tail.into();
        }
        self.path = OutputPath::c64(self.rate as f64);
        self.base = self.samples - warm;
        let from = self.cycle_at(self.base);
        let (rate, clock) = (self.rate as u32, self.clock);
        self.runner = taken_over(model, rate, clock, &self.before, &self.recent, from);
        for chip in &mut self.extra {
            chip.runner = taken_over(model, rate, clock, &chip.before, &chip.recent, from);
        }
        // Silently up to where the tune is, through the output path as the sound will be.
        let mut silent = [0.0f32; 512];
        let mut left = warm as usize;
        while left > 0 {
            let count = left.min(silent.len());
            self.mix(&mut silent[..count]);
            left -= count;
        }
    }

    /// The chips' next samples, summed, through the output path.
    fn mix(&mut self, out: &mut [f32]) {
        self.runner.process(out);
        if !self.extra.is_empty() {
            if self.scratch.len() < out.len() {
                self.scratch.resize(out.len(), 0.0);
            }
            let gain = sid_player::chip_mix_gain(1 + self.extra.len());
            for chip in &mut self.extra {
                let scratch = &mut self.scratch[..out.len()];
                chip.runner.process(scratch);
                for (sum, sample) in out.iter_mut().zip(scratch.iter()) {
                    *sum += *sample;
                }
            }
            for sum in out.iter_mut() {
                *sum *= gain;
            }
        }
        self.path.process_buf(out);
    }

    /// The next samples. Once the tune's code has stopped (a runaway, an opcode that
    /// halts) this returns the reason, every time.
    pub fn render(&mut self, out: &mut [f32]) -> Result<(), String> {
        if let Some(error) = &self.stopped {
            return Err(error.clone());
        }
        let from = self.cycle_at(self.base);
        let target = self.cycle_at(self.samples + out.len() as u64) + LOOKAHEAD;
        // Machine time, not a count of calls: some tunes change their rate as they play.
        while self.tune.machine_time() < target {
            let cycle = self.tune.machine_time();
            let writes = self.tune.play_frame().inspect_err(|error| self.stopped = Some(error.clone()))?;
            for write in writes {
                self.runner.enqueue(write.cycle.saturating_sub(from), write.addr, write.val);
                self.recent.push_back((write.cycle, write.addr, write.val));
                if let Some(register) = self.written.get_mut(write.addr as usize) {
                    *register = write.val;
                }
            }
            if !self.extra.is_empty() {
                for (chip, write) in self.tune.take_extra_writes() {
                    let Some(chip) = (chip as usize).checked_sub(1).and_then(|index| self.extra.get_mut(index)) else { continue };
                    chip.runner.enqueue(write.cycle.saturating_sub(from), write.addr, write.val);
                    chip.recent.push_back((write.cycle, write.addr, write.val));
                }
            }
            self.calls.push_back((cycle, self.written));
        }
        self.mix(out);
        self.samples += out.len() as u64;
        for sample in out.iter_mut() {
            let Some(old) = self.tail.pop_front() else { break };
            let gone = 1.0 - (self.tail.len() as f32 + 1.0) / self.tail_length as f32;
            *sample = *sample * gone + old * (1.0 - gone);
        }

        let now = self.cycle_at(self.samples);
        while self.calls.front().is_some_and(|(cycle, _)| *cycle <= now) {
            if let Some((_, registers)) = self.calls.pop_front() {
                self.heard = registers;
            }
        }
        let old = self.cycle_at(self.samples.saturating_sub(WARM_SECONDS * self.rate));
        forget(&mut self.recent, &mut self.before, old);
        for chip in &mut self.extra {
            forget(&mut chip.recent, &mut chip.before, old);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TUNE: &[u8] = include_bytes!("../../../docs/demo/clean_room.sid");
    const RATE: u32 = 48_000;

    fn play(player: &mut TunePlayer, seconds: f64) -> Vec<f32> {
        let mut out = vec![0.0; (seconds * RATE as f64) as usize];
        out.chunks_mut(512).for_each(|block| player.render(block).unwrap());
        out
    }

    #[test]
    fn it_sounds_as_the_stream_does() {
        for model in [ChipModel::Mos6581, ChipModel::Mos8580] {
            let mut stream = sid_player::stream::TuneStream::new(TUNE, Some(0), model, RATE).unwrap();
            let mut expected = vec![0.0; 2 * RATE as usize];
            stream.render(&mut expected, &mut Vec::new()).unwrap();
            assert_eq!(play(&mut TunePlayer::new(TUNE, 0, model, RATE).unwrap(), 2.0), expected);
        }
    }

    #[test]
    fn another_chip_takes_over_where_the_tune_is() {
        let mut changed = TunePlayer::new(TUNE, 0, ChipModel::Mos6581, RATE).unwrap();
        let mut whole = TunePlayer::new(TUNE, 0, ChipModel::Mos8580, RATE).unwrap();
        play(&mut changed, 3.3);
        play(&mut whole, 3.3);
        changed.set_model(ChipModel::Mos8580);
        assert_eq!(changed.model(), ChipModel::Mos8580);
        // Through the fade, then voice by voice where the other is.
        play(&mut changed, 0.1);
        play(&mut whole, 0.1);
        assert_eq!(changed.registers(), whole.registers());
        for (one, other) in changed.envelopes().iter().zip(whole.envelopes()) {
            assert!(one.abs_diff(other) <= 2, "{one} {other}");
        }
        let loudness = |sound: Vec<f32>| (sound.iter().map(|sample| sample * sample).sum::<f32>() / sound.len() as f32).sqrt();
        let (one, other) = (loudness(play(&mut changed, 1.0)), loudness(play(&mut whole, 1.0)));
        assert!((one / other - 1.0).abs() < 0.1, "{one} {other}");
    }
}
