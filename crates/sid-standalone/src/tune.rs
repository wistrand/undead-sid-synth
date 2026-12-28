//! Tune mode's checks: the extractor's own synth as the reference for what an instrument
//! taken from a tune should sound like, and renders to compare against it. See
//! "History" in agent_docs/architecture-tune-patches.md. The playing is done by the ordinary
//! instrument (`sid_params::tune::to_knobs` and `to_program`).
//!
//! `undead-sid --sid tune.sid` runs the tune in `sid-player`, lets its extractor cluster
//! the per-note register programs into patches, and plays one of them from the keyboards
//! through `PatchSynth`, which steps the program 50 times a second as the tune's own
//! player did. The panel's knobs do nothing in this mode: a register program is not 36
//! knob values, and how the two meet is the open question the spike is for. The patch
//! selector in the footer lists the tune's instruments in place of the factory patches.
//!
//! `--knobs` goes the other way round: [to_knobs] converts the extracted program to the
//! knob instrument's parameters, so the panel shows it and every knob works, at the price
//! of what knobs cannot say. `--wav` renders both and measures how far apart they are.
//!
//! Never write what this extracts into the repository: it is derived from the tune.
//!
//! Not real-time clean: `PatchSynth::frame` returns a fresh `Vec` every frame. Acceptable
//! on this program's synth thread, never in the plugin's `process`.

use sid_core::runner::SidRunner;
use sid_core::{ChipModel, PAL_CLOCK_HZ, PAL_FRAME_CYCLES};
use sid_params::params::{self, COUNT};
use sid_params::player::Player;
use sid_player::patch::{Patch, PatchSynth};

/// Frames rendered and thrown away at the start: half a second.
const SETTLE_FRAMES: u32 = 25;

/// The tune's instruments, most used first, each with the number of notes that used it.
pub fn extract(path: &str, subsong: Option<u32>) -> Result<sid_params::tune::Instruments, String> {
    let bytes = sid_player::read_tune(path).map_err(|error| format!("{path}: {error}"))?;
    sid_params::tune::extract(&bytes, subsong.unwrap_or_else(|| sid_params::tune::start_song(&bytes)))
}

pub use sid_params::tune::Knobs;

/// One extracted patch on a chip, played from a set of held keys, a frame at a time.
pub struct TunePlayer {
    synth: PatchSynth,
    runner: SidRunner,
    patch: usize,
    rate: u32,
    frame: u64,
    produced: u64,
    keys_seen: [u64; 2],
}

impl TunePlayer {
    pub fn new(patches: Vec<Patch>, patch: usize, model: ChipModel, rate: u32) -> TunePlayer {
        let patch = patch.min(patches.len().saturating_sub(1));
        let mut player = TunePlayer { synth: PatchSynth::new(patches), runner: SidRunner::new(model, rate), patch, rate, frame: 0, produced: 0, keys_seen: [0; 2] };
        // The first frame writes the master volume, which steps the chip's output level.
        // Let that drain before anything is heard, as `sid-instrument` does.
        let mut discard = Vec::new();
        for _ in 0..SETTLE_FRAMES {
            player.frame(&mut discard);
        }
        player
    }

    /// Plays what changed in the set of held keys, one bit per note. Heard from the next
    /// frame: 20 ms is the grain of a register program.
    pub fn set_keys(&mut self, keys: [u64; 2]) {
        for (word, (now, seen)) in keys.iter().zip(self.keys_seen.iter_mut()).enumerate() {
            let mut changed = *now ^ *seen;
            while changed != 0 {
                let bit = changed.trailing_zeros();
                changed &= changed - 1;
                let note = (word * 64 + bit as usize) as u8;
                if *now >> bit & 1 == 1 {
                    self.synth.note_on(note, self.patch);
                } else {
                    self.synth.note_off(note);
                }
            }
            *seen = *now;
        }
    }

    /// Steps the programs one frame and renders that frame's samples into `out`.
    pub fn frame(&mut self, out: &mut Vec<f32>) {
        let base = self.frame * PAL_FRAME_CYCLES;
        for (order, (address, value)) in self.synth.frame().into_iter().enumerate() {
            self.runner.enqueue(base + order as u64, address, value);
        }
        self.frame += 1;
        let end = self.frame * PAL_FRAME_CYCLES * self.rate as u64 / PAL_CLOCK_HZ as u64;
        out.clear();
        out.resize((end - self.produced) as usize, 0.0);
        self.produced = end;
        self.runner.process(out);
    }

}

/// The check phrase: `notes` held for a while (one second unless UNDEAD_SID_HOLD_FRAMES
/// says otherwise; tunes mostly play far shorter notes), then left to ring out, three
/// seconds in all.
const PHRASE_FRAMES: u32 = 150;

fn held(frame: u32) -> bool {
    let frames = std::env::var("UNDEAD_SID_HOLD_FRAMES").ok().and_then(|text| text.parse::<u32>().ok()).unwrap_or(50).clamp(1, 140);
    (5..5 + frames).contains(&frame)
}

fn key_bits(notes: &[u8]) -> [u64; 2] {
    let mut keys = [0u64; 2];
    for note in notes {
        keys[(*note / 64) as usize] |= 1 << (*note % 64);
    }
    keys
}

/// The check phrase played by the extracted register program.
pub fn render_program(mut player: TunePlayer, notes: &[u8]) -> Vec<f32> {
    let keys = key_bits(notes);
    let (mut out, mut block) = (Vec::new(), Vec::new());
    for frame in 0..PHRASE_FRAMES {
        player.set_keys(if held(frame) { keys } else { [0; 2] });
        player.frame(&mut block);
        out.extend_from_slice(&block);
    }
    // The instrument's output goes through the C64's output stage; so must this.
    let mut output = sid_core::analog::OutputPath::c64(player.rate as f64);
    for sample in &mut out {
        *sample = output.process(*sample as f64) as f32;
    }
    out
}

/// The check phrase played by the instrument with these plain parameter values and,
/// if given, a register program on top.
pub fn render_knobs(plain: &[i32; COUNT], program: Option<sid_instrument::Program>, notes: &[u8], rate: u32) -> Vec<f32> {
    let keys = key_bits(notes);
    let mut player = Player::new(rate);
    player.set_program(program);
    for (index, value) in plain.iter().enumerate() {
        if let Some(def) = params::def(index) {
            player.set_value(index, def.to_normalized(*value));
        }
    }
    let mut out = vec![0.0; (PHRASE_FRAMES * rate / 50) as usize];
    for (frame, block) in out.chunks_mut((rate / 50) as usize).enumerate() {
        player.set_keys(if held(frame as u32) { keys } else { [0; 2] });
        player.render(block);
    }
    out
}

pub fn rms(samples: &[f32]) -> f64 {
    (samples.iter().map(|s| (*s as f64) * (*s as f64)).sum::<f64>() / samples.len().max(1) as f64).sqrt()
}

pub fn write_wav(path: &str, rate: u32, samples: &[f32]) -> Result<(), String> {
    sid_core::trace::write_wav(std::path::Path::new(path), rate, samples).map_err(|error| format!("{path}: {error}"))
}

/// How far a render of the check phrase is from the `reference` one, in dB:
/// `specmetric`'s band distance, which ignores overall level. Each is taken from its own
/// first sound: the chip starts an attack up to 33 ms late, depending on where its
/// envelope counter stands, and the two get there by different roads. And only up to
/// where the reference falls 60 dB under its peak for good: the measure ignores level,
/// so the silence after a short note would count as much as the note.
pub fn distance(render: &[f32], reference: &[f32]) -> f64 {
    let peak = |samples: &[f32]| samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let onset = |samples: &[f32]| {
        let floor = peak(samples) / 50.0;
        samples.iter().position(|sample| sample.abs() > floor).unwrap_or(0)
    };
    let (render, reference) = (&render[onset(render)..], &reference[onset(reference)..]);
    let floor = peak(reference) / 1000.0;
    let end = reference.iter().rposition(|sample| sample.abs() > floor).map_or(reference.len(), |last| last + 1);
    let end = end.min(render.len()).min(reference.len());
    specmetric::Cfg::soasc().band_log_distance(&render[..end], &reference[..end])
}
