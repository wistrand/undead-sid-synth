//! The instrument played from normalized parameter values and a set of held keys: the
//! whole synth for a caller that has no host, such as the web page's audio thread.

use crate::chips::Chips;
use crate::params::{self, Settings};

pub use crate::chips::NO_NOTE;

/// Starts a note on `chips` ([Chips::note_on] says which chip and voice take it, and what
/// `legato` does). Every played note goes through here: the processor, the standalone
/// and the page must agree on it. No allocation.
pub fn note_on(chips: &mut Chips, note: u8, legato: bool) {
    chips.note_on(note, legato);
}

/// Samples mixed to mono per round in [Player::render].
const CHUNK: usize = 256;

pub struct Player {
    settings: Settings,
    dirty: bool,
    chips: Chips,
    /// The keys already played, one bit per note.
    keys_seen: [u64; 2],
}

impl Player {
    /// Allocates and settles the chips. Never call it from a real-time callback.
    pub fn new(sample_rate: u32) -> Player {
        let settings = Settings::new();
        Player { chips: Chips::new(settings.model, sample_rate), settings, dirty: true, keys_seen: [0; 2] }
    }

    /// Sets the parameter at `index` from a normalized value. No allocation.
    pub fn set_value(&mut self, index: usize, normalized: f64) {
        let Some(def) = params::def(index) else {
            return;
        };
        let plain = def.to_plain(normalized);
        if self.settings.plain()[index] != plain {
            self.settings.set_plain(index, plain);
            self.dirty = true;
        }
    }

    /// Sets every parameter from plain values, as a host's project does. No allocation.
    pub fn set_plain(&mut self, plain: &[i32; params::COUNT]) {
        for (index, value) in plain.iter().enumerate() {
            self.settings.set_plain(index, *value);
        }
        self.dirty = true;
    }

    /// Starts or ends one note, as a host's note event does. No allocation.
    pub fn note(&mut self, note: u8, on: bool) {
        self.settle();
        match on {
            true => note_on(&mut self.chips, note, self.settings.legato),
            false => self.chips.note_off(note),
        }
    }

    /// Sets or removes the register program every note plays. No allocation.
    pub fn set_program(&mut self, program: Option<sid_instrument::Program>) {
        if self.settings.patch.program != program {
            self.settings.patch.program = program;
            self.dirty = true;
        }
    }

    /// Plays what changed in the set of held keys, one bit per note. No allocation.
    pub fn set_keys(&mut self, keys: [u64; 2]) {
        // The count and the patch decide where a note goes: in force before the note.
        self.settle();
        for (word, (now, seen)) in keys.iter().zip(self.keys_seen.iter_mut()).enumerate() {
            let mut changed = *now ^ *seen;
            while changed != 0 {
                let bit = changed.trailing_zeros();
                changed &= changed - 1;
                let note = (word * 64 + bit as usize) as u8;
                if *now >> bit & 1 == 1 {
                    note_on(&mut self.chips, note, self.settings.legato);
                } else {
                    self.chips.note_off(note);
                }
            }
            *seen = *now;
        }
    }

    fn settle(&mut self) {
        if self.dirty {
            self.chips.set_count(self.settings.chips);
            self.chips.set_spread(self.settings.spread);
            self.chips.set_model(self.settings.model);
            self.chips.set_level(self.settings.level);
            self.chips.set_tight(self.settings.tight);
            self.chips.set_patch(&self.settings.patch);
            self.chips.set_pitch_bend(self.settings.bend);
            self.dirty = false;
        }
    }

    /// Renders the next samples of both channels. No allocation.
    pub fn render_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.settle();
        self.chips.render(left, right);
    }

    /// Renders the next samples as one channel: the mean of left and right, which with
    /// no spread is either of them. No allocation.
    pub fn render(&mut self, out: &mut [f32]) {
        self.settle();
        let (mut left, mut right) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
        for block in out.chunks_mut(CHUNK) {
            let n = block.len();
            self.chips.render(&mut left[..n], &mut right[..n]);
            for (sample, (l, r)) in block.iter_mut().zip(left.iter().zip(&right)) {
                *sample = (l + r) * 0.5;
            }
        }
    }

    /// Envelope level per voice row, 0..=255: the highest among the chips.
    pub fn envelopes(&self) -> [u8; 3] {
        self.chips.envelopes()
    }

    /// Each chip's registers and envelope levels: [Chips::registers].
    pub fn registers(&self) -> [([u8; 25], [u8; 3]); crate::chips::MAX_CHIPS] {
        self.chips.registers()
    }

    /// The note each voice holds, or [NO_NOTE]: chip by chip, three each.
    pub fn notes(&self) -> [u8; crate::chips::VOICES] {
        self.chips.notes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(notes: &[u8]) -> [u64; 2] {
        let mut keys = [0u64; 2];
        for note in notes {
            keys[*note as usize / 64] |= 1 << (*note % 64);
        }
        keys
    }

    fn held(player: &Player) -> Vec<u8> {
        let mut notes: Vec<u8> = player.notes().into_iter().filter(|note| *note != NO_NOTE).collect();
        notes.sort();
        notes
    }

    #[test]
    fn sixteenths_start_on_time_when_tight() {
        // A line of 16ths at 120 BPM, each half its length, all on one voice whose release
        // is still running: the longest a note takes before its envelope rises.
        let latest = |tight: i32| {
            let mut plain = params::default_plain();
            plain[params::index_of(params::TIGHT).unwrap()] = tight;
            let mut player = Player::new(48_000);
            player.set_plain(&plain);
            let mut one = [0.0f32];
            let mut latest = 0;
            for n in 0..24u8 {
                player.note(60 + n % 4, true);
                let mut last = player.envelopes()[0];
                let mut rise = None;
                for at in 0..6_000 {
                    if at == 3_000 {
                        player.note(60 + n % 4, false);
                    }
                    player.render(&mut one);
                    let level = player.envelopes()[0];
                    rise = rise.or((level > last).then_some(at));
                    last = level;
                }
                latest = latest.max(rise.expect("every note sounds"));
            }
            latest
        };
        assert!(latest(1) < 48, "under a millisecond: {} samples", latest(1));
        assert!(latest(0) > 1_400, "the chip's own 33 ms: {} samples", latest(0));
    }

    #[test]
    fn legato_ties_a_note_to_the_one_note_held() {
        let legato = params::index_of(params::LEGATO).unwrap();
        let mut out = [0.0f32; 512];
        // Off: two keys are two voices.
        let mut player = Player::new(44_100);
        player.set_keys(keys(&[60]));
        player.set_keys(keys(&[60, 64]));
        assert_eq!(held(&player), [60, 64]);
        // On: the second key takes the first one's voice, and the first key's release
        // does not end it.
        let mut player = Player::new(44_100);
        player.set_value(legato, 1.0);
        player.render(&mut out);
        player.set_keys(keys(&[60]));
        player.set_keys(keys(&[60, 64]));
        assert_eq!(held(&player), [64]);
        player.set_keys(keys(&[64]));
        assert_eq!(held(&player), [64]);
        // With no note held, and with two, a note is a note of its own.
        player.set_keys(keys(&[]));
        player.set_keys(keys(&[48]));
        assert_eq!(held(&player), [48]);
        let mut player = Player::new(44_100);
        player.set_keys(keys(&[60]));
        player.set_keys(keys(&[60, 64]));
        player.set_value(legato, 1.0);
        player.set_keys(keys(&[60, 64, 67]));
        assert_eq!(held(&player), [60, 64, 67]);
    }
}
