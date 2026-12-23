//! Up to four chips played as one instrument: more voices than a SID has, the way
//! machines with several SIDs got them. Every chip is a whole [Instrument] with the same
//! patch, so each has three voices and a filter of its own.
//!
//! Notes fill chip 1 first. With three notes or fewer, and no spread, the sound is that of
//! one chip whatever the count, give or take what the idle chips add (measured in the
//! tests below).

use sid_instrument::{ChipModel, Instrument, Patch};

pub const MAX_CHIPS: usize = 4;
/// Voices of all chips: chip by chip, three each.
pub const VOICES: usize = MAX_CHIPS * sid_instrument::VOICES;
/// "No note" in [Chips::notes].
pub const NO_NOTE: u8 = 255;

/// Samples rendered per chip call.
const CHUNK: usize = 256;
/// A chip's place in the stereo picture moves this fast: all the way in 10 ms.
const PAN_SECONDS: f32 = 0.01;

/// Where chip `chip` of `count` sits, -1 (left) to 1 (right), at full spread. With three
/// or four, the first chips sit nearest the middle, so few notes stay near it.
fn place(chip: usize, count: usize) -> f32 {
    match (count, chip) {
        (2, 0) => -1.0,
        (2, 1) => 1.0,
        (3, 1) => -1.0,
        (3, 2) => 1.0,
        (4, 0) => -1.0 / 3.0,
        (4, 1) => 1.0 / 3.0,
        (4, 2) => -1.0,
        (4, 3) => 1.0,
        _ => 0.0,
    }
}

/// Left and right gain at a place: both 1 in the middle, so a centered chip sounds as
/// it does alone, and one side falling to 0 at the far end.
fn gains(place: f32) -> [f32; 2] {
    [(1.0 - place).min(1.0), (1.0 + place).min(1.0)]
}

pub struct Chips {
    /// All four stay allocated, so changing the count never allocates. Only the first
    /// `count` are clocked.
    chips: Vec<Instrument>,
    count: usize,
    spread: f32,
    /// Per chip: the gains in use, moving toward those of its place.
    pan: [[f32; 2]; MAX_CHIPS],
    pan_step: f32,
    /// When each note was last started, to find the oldest when every voice is taken.
    started: [u64; 128],
    note_ons: u64,
}

impl Chips {
    /// Allocates and settles the chips. Call it off the real-time thread.
    pub fn new(model: ChipModel, sample_rate: u32) -> Chips {
        Chips {
            chips: (0..MAX_CHIPS).map(|_| Instrument::new(model, sample_rate)).collect(),
            count: 1,
            spread: 0.0,
            pan: [[1.0; 2]; MAX_CHIPS],
            pan_step: 1.0 / (PAN_SECONDS * sample_rate.max(1) as f32),
            started: [0; 128],
            note_ons: 0,
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// How many chips play, 1 to [MAX_CHIPS]. A chip taken away falls silent at once.
    /// No allocation.
    pub fn set_count(&mut self, count: usize) {
        let count = count.clamp(1, MAX_CHIPS);
        if count == self.count {
            return;
        }
        for chip in &mut self.chips[count.min(self.count)..] {
            chip.reset();
        }
        self.count = count;
    }

    /// How far the chips are spread over left and right, 0 (all in the middle) to 1.
    pub fn set_spread(&mut self, spread: f32) {
        self.spread = if spread.is_nan() { 0.0 } else { spread.clamp(0.0, 1.0) };
    }

    pub fn set_model(&mut self, model: ChipModel) {
        for chip in &mut self.chips {
            chip.set_model(model);
        }
    }

    /// Whether notes on sounding voices start on time ([Instrument::set_tight]).
    pub fn set_tight(&mut self, tight: bool) {
        for chip in &mut self.chips {
            chip.set_tight(tight);
        }
    }

    pub fn set_level(&mut self, level: f32) {
        for chip in &mut self.chips {
            chip.set_level(level);
        }
    }

    pub fn set_patch(&mut self, patch: &Patch) {
        for chip in &mut self.chips {
            chip.set_patch(patch);
        }
    }

    pub fn set_pitch_bend(&mut self, position: i32) {
        for chip in &mut self.chips {
            chip.set_pitch_bend(position);
        }
    }

    fn active(&self) -> &[Instrument] {
        &self.chips[..self.count]
    }

    /// The chip holding `note`, if any.
    fn holder(&self, note: u8) -> Option<usize> {
        self.active().iter().position(|chip| (0..sid_instrument::VOICES).any(|voice| chip.held_note(voice) == Some(note)))
    }

    /// Starts a note. Chip choice, in order: the chip already holding this note; the
    /// first chip with a voice that holds none and can take one (a source of ring or sync
    /// cannot); the chip holding the note held longest,
    /// which loses it. With `legato`, a note played while exactly one other note is held
    /// is tied to that note: its voice moves to the new pitch with no new attack, and
    /// the first note's note-off, when it comes, does nothing. With no note or with two
    /// held it is an ordinary note: an overlap alone cannot tell a line from a chord,
    /// so a chord has to be played with legato off. No allocation.
    pub fn note_on(&mut self, note: u8, legato: bool) {
        self.note_on_chord(note, legato, 0);
    }

    /// [Chips::note_on] for a note that says which chord of the program it plays
    /// ([sid_instrument::Instrument::note_on_chord]). A tied note keeps the chord of
    /// the note it is tied to. No allocation.
    pub fn note_on_chord(&mut self, note: u8, legato: bool, chord: u8) {
        let note = note.min(127);
        self.note_ons += 1;
        self.started[note as usize] = self.note_ons;
        if let Some(chip) = self.holder(note) {
            self.chips[chip].note_on_chord(note, chord);
            return;
        }
        if legato {
            let mut others = self.active().iter().enumerate().flat_map(|(chip, instrument)| (0..sid_instrument::VOICES).filter_map(move |voice| Some((chip, instrument.held_note(voice)?))));
            if let (Some((chip, from)), None) = (others.next(), others.next()) {
                self.chips[chip].note_on_tied(note, from);
                return;
            }
        }
        let free = self.active().iter().position(|chip| (0..sid_instrument::VOICES).any(|voice| chip.takes_notes(voice) && chip.held_note(voice).is_none()));
        let chip = free.unwrap_or_else(|| {
            // Every voice holds a note: the chip with the oldest gives it up, and its
            // own rule picks that same voice.
            let oldest = |chip: &Instrument| (0..sid_instrument::VOICES).filter_map(|voice| chip.held_note(voice)).map(|held| self.started[held as usize & 127]).min().unwrap_or(0);
            (0..self.count).min_by_key(|chip| oldest(&self.chips[*chip])).unwrap_or(0)
        });
        self.chips[chip].note_on_chord(note, chord);
    }

    /// Releases every voice holding `note`. No allocation.
    pub fn note_off(&mut self, note: u8) {
        for chip in &mut self.chips {
            chip.note_off(note);
        }
    }

    /// Releases every voice and silences the chips at once.
    pub fn reset(&mut self) {
        for chip in &mut self.chips {
            chip.reset();
        }
    }

    /// Envelope level per voice row, 0..=255: the highest among the chips playing.
    pub fn envelopes(&self) -> [u8; 3] {
        std::array::from_fn(|voice| self.active().iter().map(|chip| chip.envelope(voice)).max().unwrap_or(0))
    }

    /// Each chip's registers as last written ([Instrument::registers]) and its envelope
    /// levels; zeros for a chip that does not play. For display. No allocation.
    pub fn registers(&self) -> [([u8; 25], [u8; 3]); MAX_CHIPS] {
        std::array::from_fn(|index| match self.active().get(index) {
            Some(chip) => (chip.registers(), std::array::from_fn(|voice| chip.envelope(voice))),
            None => ([0; 25], [0; 3]),
        })
    }

    /// The note each voice holds, or [NO_NOTE]: chip by chip, three voices each.
    pub fn notes(&self) -> [u8; VOICES] {
        std::array::from_fn(|index| {
            let (chip, voice) = (index / sid_instrument::VOICES, index % sid_instrument::VOICES);
            if chip < self.count {
                self.chips[chip].held_note(voice).unwrap_or(NO_NOTE)
            } else {
                NO_NOTE
            }
        })
    }

    /// Renders the next samples of both channels; the two slices are taken to their
    /// shorter length. The chips' outputs are added as they are: three notes are as loud
    /// as on one chip, and more notes are louder. Every chip of the count is clocked
    /// whether it plays or not, so the sound never depends on the block size.
    /// No allocation.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        let mut scratch = [0.0f32; CHUNK];
        let mut done = 0;
        while done < len {
            let n = (len - done).min(CHUNK);
            let (left, right) = (&mut left[done..done + n], &mut right[done..done + n]);
            left.fill(0.0);
            right.fill(0.0);
            for chip in 0..self.count {
                let block = &mut scratch[..n];
                self.chips[chip].render(block);
                let target = gains(place(chip, self.count) * self.spread);
                let step = self.pan_step;
                let pan = &mut self.pan[chip];
                // Sample by sample, so the result does not depend on the block size.
                for ((l, r), sample) in left.iter_mut().zip(right.iter_mut()).zip(block.iter()) {
                    if *pan != target {
                        for side in 0..2 {
                            pan[side] += (target[side] - pan[side]).clamp(-step, step);
                        }
                    }
                    *l += sample * pan[0];
                    *r += sample * pan[1];
                }
            }
            // A chip that is not playing takes its place at once: nothing is heard of it.
            for chip in self.count..MAX_CHIPS {
                self.pan[chip] = gains(place(chip, self.count) * self.spread);
            }
            done += n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chips(count: usize) -> Chips {
        let mut chips = Chips::new(ChipModel::Mos6581, 44_100);
        chips.set_count(count);
        chips
    }

    fn held(chips: &Chips) -> Vec<u8> {
        chips.notes().into_iter().filter(|note| *note != NO_NOTE).collect()
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()))
    }

    #[test]
    fn more_chips_hold_more_notes() {
        let mut one = chips(1);
        let mut four = chips(4);
        for note in 40..52 {
            one.note_on(note, false);
            four.note_on(note, false);
        }
        assert_eq!(held(&one).len(), 3);
        assert_eq!(held(&four), (40..52).collect::<Vec<u8>>());
        // A thirteenth note takes the voice of the oldest, on the chip that has it.
        four.note_on(60, false);
        assert_eq!(held(&four)[0], 60);
        assert_eq!(held(&four).len(), 12);
        // A note-off reaches whichever chip holds the note.
        four.note_off(51);
        assert!(!held(&four).contains(&51));
    }

    #[test]
    fn a_chip_with_a_source_passes_its_third_note_on() {
        let mut two = chips(2);
        let mut patch = Patch::default();
        patch.voices[0].ring = true; // voice 3 is its source
        two.set_patch(&patch);
        for note in [40, 41, 42, 43] {
            two.note_on(note, false);
        }
        assert_eq!(two.notes()[..6], [40, 41, NO_NOTE, 42, 43, NO_NOTE]);
        // Full: the oldest goes.
        two.note_on(44, false);
        assert_eq!(two.notes()[..6], [44, 41, NO_NOTE, 42, 43, NO_NOTE]);
        // Nothing but sources: no note, and no panic.
        patch.voices.iter_mut().for_each(|voice| voice.sync = true);
        two.set_patch(&patch);
        two.note_on(50, false);
        two.note_on(51, true);
        assert!(held(&two).is_empty());
    }

    #[test]
    fn three_notes_sound_the_same_on_any_count() {
        let render = |count: usize| {
            let mut chips = chips(count);
            let (mut left, mut right) = (vec![0.0f32; 4000], vec![0.0f32; 4000]);
            for note in [48, 52, 55] {
                chips.note_on(note, false);
            }
            chips.render(&mut left, &mut right);
            assert_eq!(left, right);
            left
        };
        let (one, four) = (render(1), render(4));
        assert!(peak(&one) > 0.01);
        let apart: Vec<f32> = one.iter().zip(&four).map(|(a, b)| a - b).collect();
        assert!(peak(&apart) < 1e-4, "idle chips add {}", peak(&apart));
    }

    #[test]
    fn spread_puts_chips_left_and_right() {
        let mut chips = chips(2);
        chips.set_spread(1.0);
        let (mut left, mut right) = (vec![0.0f32; 8000], vec![0.0f32; 8000]);
        // Let the places settle, then play one note: it is on chip 1, at the left.
        chips.render(&mut left, &mut right);
        chips.note_on(48, false);
        chips.render(&mut left, &mut right);
        assert!(peak(&left) > 0.01);
        assert!(peak(&right) < 1e-4, "right has {}", peak(&right));
    }

    #[test]
    fn the_block_size_does_not_change_the_sound() {
        let render = |block: usize| {
            let mut chips = chips(3);
            let (mut left, mut right) = (vec![0.0f32; 3000], vec![0.0f32; 3000]);
            for note in [40, 44, 47, 52, 56] {
                chips.note_on(note, false);
            }
            chips.set_spread(0.7);
            for (l, r) in left.chunks_mut(block).zip(right.chunks_mut(block)) {
                chips.render(l, r);
            }
            (left, right)
        };
        assert!(render(3000) == render(64));
    }

    #[test]
    fn legato_ties_across_the_count() {
        let mut chips = chips(4);
        chips.note_on(60, true);
        chips.note_on(64, true);
        assert_eq!(held(&chips), [64]);
        chips.note_off(60);
        assert_eq!(held(&chips), [64]);
    }

    #[test]
    fn a_chip_taken_away_holds_nothing() {
        let mut chips = chips(2);
        for note in 40..46 {
            chips.note_on(note, false);
        }
        chips.set_count(1);
        assert_eq!(held(&chips), [40, 41, 42]);
        chips.set_count(2);
        assert_eq!(held(&chips), [40, 41, 42]);
    }
}
