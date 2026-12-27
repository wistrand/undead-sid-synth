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

/// [note_on] for a key with a velocity, 0 to 1 (MIDI's 1 to 127 over 127): the grains'
/// level for that note ([Chips::note_on_touch]), from a quarter for the softest key to
/// full for the hardest, as the lab's keyboard has it. The chip's own notes do not hear it.
pub fn note_on_velocity(chips: &mut Chips, note: u8, legato: bool, velocity: f32) {
    chips.note_on_touch(note, legato, 0, 0.25 + 0.75 * velocity.clamp(0.0, 1.0));
}

/// The pitch wheel in cents, for the grains ([Chips::set_grains]).
pub fn bend_cents(settings: &Settings) -> i32 {
    (settings.bend as i64 * settings.patch.bend_range as i64 * 100 / 8192) as i32
}

/// Samples mixed to mono per round in [Player::render].
const CHUNK: usize = 256;

pub struct Player {
    settings: Settings,
    dirty: bool,
    chips: Chips,
    /// The keys already played, one bit per note.
    keys_seen: [u64; 2],
    rate: u32,
    /// Whether the grains' note is captured here when grains are switched on
    /// ([Player::capture_when_switched_on]), and whether they were on.
    capture_here: bool,
    grains_on: bool,
    /// The count of asks last given to [Player::capture_asked], and whether one waits.
    asks: u32,
    asked: bool,
}

impl Player {
    /// Allocates and settles the chips. Never call it from a real-time callback.
    pub fn new(sample_rate: u32) -> Player {
        let settings = Settings::new();
        Player { chips: Chips::new(settings.model, sample_rate), settings, dirty: true, keys_seen: [0; 2], rate: sample_rate, capture_here: false, grains_on: false, asks: 0, asked: false }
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

    /// Captures one note of the sound as it stands now, for the grains
    /// ([crate::grains::Source::capture]). Runs the note and allocates: never from a
    /// real-time callback where that matters.
    pub fn capture_grains(&mut self, sample_rate: u32) {
        let source = self.grain_capture(sample_rate)();
        self.set_grain_source(source);
    }

    /// [Player::capture_grains] in two parts, for a caller with a thread to spare: what
    /// this returns captures the note of the sound as it stands now, anywhere, and
    /// [Player::set_grain_source] takes the result.
    pub fn grain_capture(&self, sample_rate: u32) -> impl FnOnce() -> Box<crate::grains::Source> + Send + 'static {
        let (model, patch, tight) = (self.settings.model, self.settings.patch.clone(), self.settings.tight);
        move || Box::new(crate::grains::Source::capture(model, sample_rate, &patch, tight))
    }

    /// The grains play this source from now on; the one before it goes out under it and
    /// is dropped here once silent.
    pub fn set_grain_source(&mut self, source: Box<crate::grains::Source>) {
        drop(self.chips.set_source(Some(source)));
        self.dirty = true;
    }

    /// Whether the Grains parameter is on.
    pub fn grains_on(&self) -> bool {
        self.settings.grains.on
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

    /// From now on the grains' note is captured where the parameters are applied, at the
    /// moment grains are switched on: for a caller with no thread to make it on (the web
    /// page's and the standalone's audio side). The capture runs a note and allocates,
    /// which is heard as a gap of some tens of milliseconds, once. The plugin does not
    /// use this: its processor makes the note on a thread of its own.
    pub fn capture_when_switched_on(&mut self) {
        self.capture_here = true;
    }

    /// The count of the panel's asks for a new capture (RECAPTURE, a patch chosen with
    /// grains on) as it stands: when it has moved and grains are on, the note is captured
    /// where the parameters are next applied. Give the values and the program first.
    /// Only after [Player::capture_when_switched_on].
    pub fn capture_asked(&mut self, count: u32) {
        if count != self.asks {
            self.asks = count;
            self.asked = true;
            self.dirty = true;
        }
    }

    /// [Chips::capture_due]: for a caller that captures on a thread of its own.
    pub fn capture_due(&mut self) -> bool {
        self.chips.capture_due()
    }

    fn settle(&mut self) {
        drop(self.chips.take_left());
        if self.capture_here && self.chips.capture_due() {
            self.asked = true;
        }
        if self.capture_here && (self.settings.grains.on != self.grains_on || self.asked) {
            let switched = self.settings.grains.on != self.grains_on;
            self.grains_on = self.settings.grains.on;
            if self.grains_on && (switched || self.asked) {
                self.capture_grains(self.rate);
            }
            self.asked = false;
        }
        if self.dirty {
            self.chips.set_count(self.settings.chips);
            self.chips.set_spread(self.settings.spread);
            self.chips.set_model(self.settings.model);
            self.chips.set_level(self.settings.level);
            self.chips.set_tight(self.settings.tight);
            self.chips.set_patch(&self.settings.patch);
            self.chips.set_pitch_bend(self.settings.bend);
            self.chips.set_grains(&self.settings.grains, &self.settings.patch, self.settings.level, bend_cents(&self.settings));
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

    /// The grains that sound: [Chips::grain_view].
    pub fn grain_view(&self) -> [u64; crate::grains::VIEW_WORDS] {
        self.chips.grain_view()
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
