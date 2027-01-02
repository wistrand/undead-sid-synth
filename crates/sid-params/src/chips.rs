//! Up to four chips played as one instrument: more voices than a SID has, the way
//! machines with several SIDs got them. Every chip is a whole [Instrument] with the same
//! patch, so each has three voices and a filter of its own.
//!
//! Notes fill chip 1 first. With three notes or fewer, and no spread, the sound is that of
//! one chip whatever the count, give or take what the idle chips add (measured in the
//! tests below).

use sid_instrument::{ChipModel, Instrument, Patch};

use crate::grains::{GrainParams, Source};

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
    /// For capturing the grains' note again by itself ([Chips::capture_due]): the sound
    /// as it stands, the stale sound waited on and for how many samples, and the one last
    /// asked for, so that each is asked for once.
    tight_now: bool,
    patch_now: Option<Patch>,
    stale: Option<(ChipModel, Patch, bool)>,
    stale_for: u32,
    stale_asked: Option<(ChipModel, Patch, bool)>,
    /// The patch's note as grains, where one was captured ([Chips::set_source]), and
    /// whether notes go to it.
    source: Option<Box<Source>>,
    /// The source before it, while it goes out, and after that until [Chips::take_left]
    /// hands it back.
    leaving: Option<Box<Source>>,
    grains: bool,
    /// The filter outputs of the patch last set and the voices that go through the filter,
    /// and the mend over a change of them: samples left of it, its length, the chips' sound
    /// when it began and their last sample.
    outputs: Option<([bool; 3], [bool; 3])>,
    model: Option<ChipModel>,
    mend: u32,
    mend_samples: u32,
    held: [f32; 2],
    last: [f32; 2],
    /// What is added to the chips' sound after a mend, and what is left of it a sample on.
    settle: [f32; 2],
    settle_keep: f32,
    /// Whether a sample was rendered yet.
    heard: bool,
}

/// How long the chips' sound stands where it stood when a filter output or a voice's way
/// through the filter was switched: the chip's spike is in the first millisecond.
const MEND_SECONDS: f32 = 0.006;
/// The time constant of the chip's output stage (6.5 Hz in `sid-core`), in seconds. A voice
/// that goes into the filter or out of it takes its share of the chip's DC level along, and
/// the output stage lets that step go this slowly: with no key held, a thump as tall as
/// full scale on the 6581 at a patch change (measured 2027-01-02: -1.01 from INIT to DEEP
/// BASS, 0.09 on the 8580). What the sound is off by when the mend ends is added to it
/// and goes away at this pace, so the step is met by its opposite. Never make a tune's own
/// register writes pass through this: the step is the chip's, and theirs to make.
const SETTLE_SECONDS: f32 = 0.0245;
/// How long a changed sound stands, with no key held, before its note is captured again.
const RECAPTURE_SECONDS: f32 = 0.15;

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
            tight_now: false,
            patch_now: None,
            stale: None,
            stale_for: 0,
            stale_asked: None,
            source: None,
            leaving: None,
            outputs: None,
            model: Some(model),
            // The first samples come in from silence: a fresh 6581 with a filter output on
            // starts with a spike (0.92 at its first sample, measured 2026-12-27).
            mend: ((MEND_SECONDS * sample_rate as f32) as u32).max(1),
            mend_samples: ((MEND_SECONDS * sample_rate as f32) as u32).max(1),
            held: [0.0; 2],
            last: [0.0; 2],
            settle: [0.0; 2],
            settle_keep: (-1.0 / (SETTLE_SECONDS * sample_rate.max(1) as f32)).exp(),
            heard: false,
            grains: false,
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
        // Before anything was heard there is no sound to come back from, and the count an
        // instrument is set up with is not a change of it. Only here: a filter output
        // set at the start is blended in, since a fresh 6581 answers it with a spike
        // (0.92 at the first sample, measured 2026-12-27).
        if !self.heard {
            return;
        }
        // A chip that joins is written all its registers at once, and one that leaves
        // stops mid-wave: both a click, the first far louder than a note (measured 1.77
        // for three joining with a filter output on; user's report, 2026-12-27).
        self.blend();
    }

    /// How far the chips are spread over left and right, 0 (all in the middle) to 1.
    pub fn set_spread(&mut self, spread: f32) {
        self.spread = if spread.is_nan() { 0.0 } else { spread.clamp(0.0, 1.0) };
    }

    /// From now the chips' sound stands where it is for [MEND_SECONDS], and goes on from there.
    fn blend(&mut self) {
        self.mend = self.mend_samples;
        self.held = self.last;
    }

    pub fn set_model(&mut self, model: ChipModel) {
        // The other chip starts from all its registers: as a chip that joins.
        if self.model != Some(model) {
            if self.model.is_some() {
                self.blend();
            }
            self.model = Some(model);
        }
        for chip in &mut self.chips {
            chip.set_model(model);
        }
    }

    /// Whether notes on sounding voices start on time ([Instrument::set_tight]).
    pub fn set_tight(&mut self, tight: bool) {
        self.tight_now = tight;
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
        self.patch_now = Some(*patch);
        // A filter output switched on or off is a spike from the chip, as tall as a loud
        // note and a millisecond long, with or without a note: a click at a patch change
        // (user, 2026-12-27). The sound is mended over it ([MEND_SECONDS]). A voice that
        // goes into the filter or out of it is a step ([SETTLE_SECONDS]), and with no
        // output on no voice goes into it.
        let on = [patch.low_pass, patch.band_pass, patch.high_pass];
        let through = if on.contains(&true) { patch.voices.map(|voice| voice.filtered) } else { [false; 3] };
        let outputs = Some((on, through));
        if self.outputs.is_some() && self.outputs != outputs {
            self.blend();
        }
        self.outputs = outputs;
        for chip in &mut self.chips {
            chip.set_patch(patch);
        }
    }

    pub fn set_pitch_bend(&mut self, position: i32) {
        for chip in &mut self.chips {
            chip.set_pitch_bend(position);
        }
    }

    /// Puts a captured note in place and gives back the one before, to be dropped off the
    /// audio thread: dropping frees memory. Notes held on the old one are let go with it;
    /// the chips' own notes play on. No allocation.
    pub fn set_source(&mut self, mut source: Option<Box<Source>>) -> Option<Box<Source>> {
        // The one that sounds goes out while the new one comes in, with the notes that are
        // held: a cut is a click. One that was still going out is given back at once.
        if let (Some(new), Some(old)) = (&mut source, &mut self.source) {
            let held = old.held();
            for note in (0..128u8).filter(|note| held[*note as usize / 64] >> (note % 64) & 1 == 1) {
                new.note_on(note, old.level_of(note));
            }
            if held == [0; 2] || old.strikes() {
                // Nothing held, or strokes, which are not started again on the new one:
                // what still sounds plays to its end under it.
                old.ring_out();
            } else {
                new.fade(false);
                old.reset();
                old.fade(true);
            }
        }
        // One before it that still rings stays where it is when the one replaced has
        // nothing to say: a second capture while a tail rings would cut the tail.
        let keep = self.leaving.as_ref().is_some_and(|leaving| !leaving.silent()) && self.source.as_ref().is_some_and(|old| old.idle()) && source.is_some();
        let old = std::mem::replace(&mut self.source, source);
        if keep {
            return old;
        }
        match old {
            // With a successor it goes out first; with none it stops here.
            Some(old) if self.source.is_some() => std::mem::replace(&mut self.leaving, Some(old)),
            old => old,
        }
    }

    /// The source that has gone out, once it is silent: for the caller to drop where
    /// freeing memory is allowed. No allocation.
    pub fn take_left(&mut self) -> Option<Box<Source>> {
        if self.leaving.as_ref().is_some_and(|source| source.silent()) {
            self.leaving.take()
        } else {
            None
        }
    }

    /// Whether the grains' note should be captured again now: grains are on, the sound
    /// is another than the one the note was captured from (a voice or modulation knob,
    /// the chip, tight timing or the program; not the filter, which is heard as it
    /// stands), no key is held, and it has stood so for [RECAPTURE_SECONDS] of sound, so
    /// that a knob being turned is captured when it rests. True once for each such sound.
    /// Counted in rendered samples: the same whatever the blocks. No allocation.
    pub fn capture_due(&mut self) -> bool {
        if self.stale_for < (RECAPTURE_SECONDS / MEND_SECONDS) as u32 * self.mend_samples.max(1) {
            return false;
        }
        self.stale_for = 0;
        self.stale_asked = self.stale;
        true
    }

    /// The grains that sound ([Source::view]); zeros without a source. No allocation.
    pub fn grain_view(&self) -> [u64; crate::grains::VIEW_WORDS] {
        self.source.as_ref().map_or([0; crate::grains::VIEW_WORDS], |source| source.view())
    }

    pub fn has_source(&self) -> bool {
        self.source.is_some()
    }

    /// The grain parameters, with the patch's filter and the level the grains share with
    /// the chips. With grains on and a source, a new note plays grains; without a source
    /// it plays the chips as ever, so nothing is silent while the first one is made. A
    /// note keeps what it started on. No allocation.
    pub fn set_grains(&mut self, params: &GrainParams, patch: &Patch, level: f32, bend_cents: i32) {
        self.grains = params.on;
        if let Some(source) = &mut self.source {
            // WIDE spreads the chips, and of grains each one.
            source.set_wide(self.spread);
            source.set(params, patch, level);
            source.set_bend_cents(bend_cents);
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
        self.note_on_touch(note, legato, chord, 1.0);
    }

    /// [Chips::note_on_chord] for a note that says how hard its key was struck, 0 to 1.
    /// Heard in the grains alone, as their level: the chip plays every note alike.
    /// No allocation.
    pub fn note_on_touch(&mut self, note: u8, legato: bool, chord: u8, level: f32) {
        let note = note.min(127);
        if self.grains {
            if let Some(source) = &mut self.source {
                return source.note_on(note, level);
            }
        }
        self.note_ons += 1;
        self.started[note as usize] = self.note_ons;
        if let Some(chip) = self.holder(note) {
            self.chips[chip].note_on_chord(note, chord);
            return;
        }
        if legato {
            // A stacked note is on all three voices of its chip: counted once.
            let voices = if self.patch_now.is_some_and(|patch| patch.stack) { 1 } else { sid_instrument::VOICES };
            let mut others = self.active().iter().enumerate().flat_map(|(chip, instrument)| (0..voices).filter_map(move |voice| Some((chip, instrument.held_note(voice)?))));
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
        if let Some(source) = &mut self.source {
            source.note_off(note);
        }
    }

    /// Releases every voice and silences the chips at once.
    pub fn reset(&mut self) {
        for chip in &mut self.chips {
            chip.reset();
        }
        if let Some(source) = &mut self.source {
            source.reset();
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
        self.render_chips(&mut left[..len], &mut right[..len]);
        // The grains on top, whenever there is a source: its engine runs whether a note is
        // held or not, so the sound does not depend on the block size.
        self.heard |= len > 0;
        let now = match (self.model, &self.patch_now) {
            (Some(model), Some(patch)) if self.grains => Some(Source::made_of(model, patch, self.tight_now)),
            _ => None,
        };
        let waits = now.is_some_and(|now| Some(now) != self.stale_asked && self.source.as_ref().is_some_and(|source| source.held() == [0; 2] && source.stale(&now)));
        if waits && now == self.stale {
            self.stale_for = self.stale_for.saturating_add(len as u32);
        } else {
            self.stale = if waits { now } else { None };
            self.stale_for = 0;
        }
        if let Some(source) = &mut self.source {
            source.render_add(&mut left[..len], &mut right[..len]);
        }
        if let Some(source) = self.leaving.as_mut().filter(|source| !source.silent()) {
            source.render_add(&mut left[..len], &mut right[..len]);
        }
    }

    fn render_chips(&mut self, left: &mut [f32], right: &mut [f32]) {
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
            // Over a switched filter output: the sound stands where it stood, and then
            // goes on from there, off by what the chips moved, which goes away at the pace
            // of their output stage. Sample by sample, as above.
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                if self.mend > 0 {
                    self.mend -= 1;
                    if self.mend == 0 {
                        self.settle = [self.held[0] - *l, self.held[1] - *r];
                    }
                    *l = self.held[0];
                    *r = self.held[1];
                } else if self.settle != [0.0; 2] {
                    *l += self.settle[0];
                    *r += self.settle[1];
                    for side in &mut self.settle {
                        *side *= self.settle_keep;
                        if side.abs() < 1e-6 {
                            *side = 0.0;
                        }
                    }
                }
                self.last = [*l, *r];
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

    #[test]
    fn a_patch_change_with_no_key_held_is_no_thump() {
        // With no key held a patch change is silent, on both chips: the voices that go
        // into the filter take their share of the chip's DC level along, which was a thump
        // as tall as full scale on the 6581 before the sound was settled over it.
        use crate::patches::FACTORY;
        let patch_of = |name: &str| {
            let mut plain = crate::params::default_plain();
            for (index, value) in FACTORY.iter().find(|patch| patch.name == name).unwrap().plain() {
                plain[index] = value;
            }
            crate::params::Settings::from_plain(&plain).patch
        };
        for model in [ChipModel::Mos6581, ChipModel::Mos8580] {
            let mut chips = Chips::new(model, 48_000);
            let (mut left, mut right) = (vec![0.0f32; 24_000], vec![0.0f32; 24_000]);
            chips.set_patch(&patch_of("INIT"));
            chips.render(&mut left, &mut right);
            for name in ["DEEP BASS", "INIT", "NIGHT DRIVE", "INIT"] {
                chips.set_patch(&patch_of(name));
                // In blocks of another size each time: the mend does not depend on it.
                for (l, r) in left.chunks_mut(name.len() * 37).zip(right.chunks_mut(name.len() * 37)) {
                    chips.render(l, r);
                }
                let peak = left.iter().chain(&right).fold(0.0f32, |peak, sample| peak.max(sample.abs()));
                assert!(peak < 0.01, "{model:?}, to {name}: {peak}");
            }
        }
    }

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
