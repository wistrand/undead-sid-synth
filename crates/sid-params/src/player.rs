//! The instrument played from normalized parameter values and a set of held keys: the
//! whole synth for a caller that has no host, such as the web page's audio thread.

use sid_instrument::Instrument;

use crate::params::{self, Settings};

/// "No note" in [Player::notes].
pub const NO_NOTE: u8 = 255;

pub struct Player {
    settings: Settings,
    dirty: bool,
    instrument: Instrument,
    /// The keys already played, one bit per note.
    keys_seen: [u64; 2],
}

impl Player {
    /// Allocates and settles the chips. Never call it from a real-time callback.
    pub fn new(sample_rate: u32) -> Player {
        let settings = Settings::new();
        Player { instrument: Instrument::new(settings.model, sample_rate), settings, dirty: true, keys_seen: [0; 2] }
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

    /// Sets or removes the register program every note plays. No allocation.
    pub fn set_program(&mut self, program: Option<sid_instrument::Program>) {
        if self.settings.patch.program != program {
            self.settings.patch.program = program;
            self.dirty = true;
        }
    }

    /// Plays what changed in the set of held keys, one bit per note. No allocation.
    pub fn set_keys(&mut self, keys: [u64; 2]) {
        for (word, (now, seen)) in keys.iter().zip(self.keys_seen.iter_mut()).enumerate() {
            let mut changed = *now ^ *seen;
            while changed != 0 {
                let bit = changed.trailing_zeros();
                changed &= changed - 1;
                let note = (word * 64 + bit as usize) as u8;
                if *now >> bit & 1 == 1 {
                    self.instrument.note_on(note);
                } else {
                    self.instrument.note_off(note);
                }
            }
            *seen = *now;
        }
    }

    /// Renders the next mono samples. No allocation.
    pub fn render(&mut self, out: &mut [f32]) {
        if self.dirty {
            self.instrument.set_model(self.settings.model);
            self.instrument.set_level(self.settings.level);
            self.instrument.set_patch(&self.settings.patch);
            self.instrument.set_pitch_bend(self.settings.bend);
            self.dirty = false;
        }
        self.instrument.render(out);
    }

    /// Envelope level per voice, 0..=255.
    pub fn envelopes(&self) -> [u8; 3] {
        std::array::from_fn(|voice| self.instrument.envelope(voice))
    }

    /// The note each voice holds, or [NO_NOTE].
    pub fn notes(&self) -> [u8; 3] {
        std::array::from_fn(|voice| self.instrument.held_note(voice).unwrap_or(NO_NOTE))
    }
}
