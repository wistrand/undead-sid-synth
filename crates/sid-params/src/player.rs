//! The instrument played from normalized parameter values and a set of held keys: the
//! whole synth for a caller that has no host, such as the web page's audio thread.

use sid_instrument::Instrument;

use crate::params::{self, Settings};

/// "No note" in [Player::notes].
pub const NO_NOTE: u8 = 255;

/// Starts a note. With `legato`, a note played while exactly one other note is held is
/// tied to that note: the voice moves to the new pitch with no new attack, and the
/// first note's note-off, when it comes, does nothing. With no note or with two held it
/// is an ordinary note: an overlap alone cannot tell a line from a chord, so a chord
/// has to be played with legato off. No allocation.
pub fn note_on(instrument: &mut Instrument, note: u8, legato: bool) {
    if legato {
        let mut others = (0..sid_instrument::VOICES).filter_map(|voice| instrument.held_note(voice)).filter(|held| *held != note);
        if let (Some(from), None) = (others.next(), others.next()) {
            // Still an ordinary note if this one is already held.
            instrument.note_on_tied(note, from);
            return;
        }
    }
    instrument.note_on(note);
}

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
                    note_on(&mut self.instrument, note, self.settings.legato);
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
