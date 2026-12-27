//! Factory patches, written for this project. Never add a patch taken from a tune.
//!
//! A patch sets the three voice rows, the filter and the modulation. It leaves the chip
//! model, the output level and the pitch-bend range alone, so stepping through patches
//! never changes revision, loudness or how the wheel feels. The exception is the last nine,
//! the sounds for the grains ([GRAIN_SOUNDS]): they switch to the 8580 and set the grain
//! knobs, and both stay as they are when the next patch is chosen. Selecting one is nothing but
//! 44 ordinary parameter edits: the host records and saves them like any others, and no
//! patch number is stored anywhere.
//!
//! Never reorder or rename the entries of a published build without telling the user.

use crate::params::{self, VOICE_BASE};

/// Waveform plain values.
const TRI: i32 = 0;
const SAW: i32 = 1;
const PULSE: i32 = 2;
const NOISE: i32 = 3;

pub struct Factory {
    pub name: &'static str,
    /// Per voice: waveform, tune, pulse width, attack, decay, sustain, release.
    pub voices: [[i32; 7]; 3],
    /// Cutoff, resonance, low-pass, band-pass, high-pass.
    pub filter: [i32; 5],
    /// Vibrato rate, depth, delay; pulse sweep rate, depth; arpeggio, arpeggio speed.
    pub modulation: [i32; 7],
    /// Per voice: ring modulation, hard sync. Either makes the voice before it on the chip
    /// (3, 1, 2) a source, which plays no notes.
    pub carriers: [[i32; 2]; 3],
    /// Pitch sweep in semitones, and its time.
    pub sweep: [i32; 2],
}

/// No ring, no sync, and no sweep: the parameter defaults.
const ALONE: [[i32; 2]; 3] = [[0, 0]; 3];
const NO_SWEEP: [i32; 2] = [0, 10];
/// Voice 1 listens to voice 3 by ring modulation or by sync, and voice 3 to voice 2. That
/// leaves one voice to play, so every key sounds the same: one note per chip. Tune 2 and 3
/// alike and the sync between them changes nothing.
const RING_ON_1: [[i32; 2]; 3] = [[1, 0], [0, 0], [0, 1]];
const SYNC_ON_1: [[i32; 2]; 3] = [[0, 1], [0, 0], [0, 1]];

/// No modulation: the parameter defaults.
const STILL: [i32; 7] = [0, 0, 0, 0, 0, 0, 2];
/// Arpeggio plain values.
const ARP_OCTAVE: i32 = 1;
const ARP_FIFTH: i32 = 2;
const ARP_MAJOR: i32 = 3;
const ARP_MINOR: i32 = 4;
const ARP_MAJOR_OCTAVE: i32 = 5;
const ARP_MINOR_OCTAVE: i32 = 6;

/// All three voices alike, so chords sound even.
const fn even(name: &'static str, voice: [i32; 7], filter: [i32; 5]) -> Factory {
    moving(name, voice, filter, STILL)
}

const fn moving(name: &'static str, voice: [i32; 7], filter: [i32; 5], modulation: [i32; 7]) -> Factory {
    Factory { name, voices: [voice, voice, voice], filter, modulation, carriers: ALONE, sweep: NO_SWEEP }
}

/// One voice played through another: `voice` is heard, `source` is tuned semitones from it.
const fn crossed(name: &'static str, voice: [i32; 7], source: i32, filter: [i32; 5], modulation: [i32; 7], carriers: [[i32; 2]; 3], sweep: [i32; 2]) -> Factory {
    let silent = [SAW, source, 2048, 1, 6, 10, 6];
    Factory { name, voices: [voice, silent, silent], filter, modulation, carriers, sweep }
}

const OPEN: [i32; 5] = [1024, 0, 0, 0, 0];

pub const FACTORY: &[Factory] = &[
    // The parameter defaults.
    even("INIT", [PULSE, 0, 2048, 1, 6, 10, 6], OPEN),
    even("NIGHT DRIVE", [PULSE, 0, 1200, 0, 8, 9, 9], [900, 8, 1, 0, 0]),
    even("GLASS PAD", [TRI, 0, 2048, 9, 10, 12, 11], OPEN),
    even("SAW STRINGS", [SAW, 0, 2048, 8, 9, 11, 10], [1300, 3, 1, 0, 0]),
    even("THIN REED", [PULSE, 0, 400, 2, 6, 11, 5], [1100, 6, 0, 1, 0]),
    even("PLUCK", [PULSE, 0, 2048, 0, 7, 0, 7], [1000, 5, 1, 0, 0]),
    even("DEEP BASS", [PULSE, -12, 2048, 0, 8, 6, 4], [500, 9, 1, 0, 0]),
    even("NOISE HIT", [NOISE, 0, 2048, 0, 5, 0, 5], [600, 0, 0, 0, 1]),
    // One color per voice: successive notes rotate through them.
    Factory {
        name: "THREE COLORS",
        voices: [[TRI, 0, 2048, 1, 7, 10, 7], [SAW, 0, 2048, 1, 7, 10, 7], [PULSE, 0, 1000, 1, 7, 10, 7]],
        filter: OPEN,
        modulation: STILL,
        carriers: ALONE,
        sweep: NO_SWEEP,
    },
    // Added with the modulation parameters. A slow pulse-width sweep, the SID lead sound.
    moving("SWEEP LEAD", [PULSE, 0, 2048, 0, 8, 11, 7], [1400, 4, 1, 0, 0], [6, 5, 4, 5, 10, 0, 2]),
    // One key plays a whole chord, a step every tick.
    moving("ARP MINOR", [PULSE, 0, 1400, 0, 7, 9, 6], OPEN, [0, 0, 0, 3, 6, ARP_MINOR, 1]),
    moving("ARP MAJOR", [PULSE, 0, 1400, 0, 7, 9, 6], OPEN, [0, 0, 0, 3, 6, ARP_MAJOR, 1]),
    moving("SOLO SAW", [SAW, 0, 2048, 1, 8, 11, 7], [1500, 5, 1, 0, 0], [7, 7, 5, 0, 0, 0, 2]),
    // A wide, slow sweep under a soft attack: the moving pad.
    moving("PWM PAD", [PULSE, 0, 2048, 9, 9, 12, 11], [1200, 2, 1, 0, 0], [0, 0, 0, 2, 13, 0, 2]),
    // A fast shallow sweep thickens a filtered bass without sounding like a sweep.
    moving("FAT BASS", [PULSE, -12, 1600, 0, 8, 8, 5], [650, 10, 1, 0, 0], [0, 0, 0, 11, 5, 0, 2]),
    // Octave jumps every tick: the bubbling bass of many game tunes.
    moving("OCTAVE BASS", [PULSE, -12, 1024, 0, 7, 7, 4], [800, 7, 1, 0, 0], [0, 0, 0, 4, 6, ARP_OCTAVE, 3]),
    moving("FIFTH DRONE", [SAW, 0, 2048, 6, 9, 12, 10], [1000, 6, 0, 1, 0], [3, 3, 6, 0, 0, ARP_FIFTH, 8]),
    // Slower steps are heard as notes, not as a chord.
    moving("SLOW ARP MINOR", [TRI, 0, 2048, 0, 6, 8, 6], OPEN, [0, 0, 0, 0, 0, ARP_MINOR_OCTAVE, 6]),
    moving("SLOW ARP MAJOR", [TRI, 0, 2048, 0, 6, 8, 6], OPEN, [0, 0, 0, 0, 0, ARP_MAJOR_OCTAVE, 6]),
    moving("WOBBLE FLUTE", [TRI, 0, 2048, 4, 7, 12, 7], OPEN, [8, 5, 3, 0, 0, 0, 2]),
    // Deep fast vibrato from the first tick.
    moving("SIREN", [SAW, 0, 2048, 0, 6, 13, 6], [1600, 9, 0, 1, 0], [12, 15, 0, 0, 0, 0, 2]),
    // A plucked chord: no sustain, so each key is one short broken chord.
    moving("CHORD PLUCK", [PULSE, 0, 900, 0, 8, 0, 8], [1300, 4, 1, 0, 0], [0, 0, 0, 6, 4, ARP_MAJOR, 1]),
    // Three colors again, now moving. The sweep is audible only on the two pulse voices;
    // the third sounds an octave up.
    Factory {
        name: "MOVING COLORS",
        voices: [[PULSE, 0, 1400, 1, 7, 10, 7], [SAW, 0, 2048, 1, 7, 10, 7], [PULSE, 12, 3000, 1, 7, 9, 7]],
        filter: [1100, 5, 1, 0, 0],
        modulation: [5, 4, 5, 4, 9, 0, 2],
        carriers: ALONE,
        sweep: NO_SWEEP,
    },
    // Added with ring, sync and the pitch sweep. The sweep falls two octaves to the fifth.
    crossed("SYNC LEAD", [SAW, 7, 2048, 0, 8, 11, 7], 0, [1500, 4, 1, 0, 0], [6, 4, 8, 0, 0, 0, 2], SYNC_ON_1, [24, 11]),
    // An interval between the notes of the scale's own overtones: struck metal.
    crossed("RING BELL", [TRI, 0, 2048, 0, 10, 0, 10], 18, OPEN, STILL, RING_ON_1, NO_SWEEP),
    crossed("METAL DROP", [TRI, 0, 2048, 0, 9, 0, 9], 11, OPEN, STILL, RING_ON_1, [24, 9]),
    // Written to be played as grains ([GRAIN_SOUNDS]): away from the chip's own sound,
    // toward bowed, struck and blown instruments. Chosen by ear by the user from thirteen
    // (2026-12-27). Their cutoffs are the 8580's, which they switch to: its filter is the
    // cleaner one, and the same numbers on a 6581 are far darker.
    moving("GRAIN STRINGS", [SAW, 0, 2048, 9, 9, 13, 10], [380, 1, 1, 0, 0], [6, 2, 7, 0, 0, 0, 2]),
    moving("GRAIN CELLO", [PULSE, -12, 1300, 8, 9, 13, 9], [260, 4, 1, 0, 0], [7, 3, 6, 3, 5, 0, 2]),
    moving("GRAIN BRASS", [SAW, 0, 2048, 7, 9, 12, 8], [300, 6, 1, 0, 0], [6, 2, 9, 0, 0, 0, 2]),
    // Struck and plucked: each key a stroke of a few whole grains (ONCE with no scan).
    // Chosen by ear by the user from twelve (2026-12-27). The release is the damper.
    even("GRAIN FELT", [TRI, 0, 2048, 0, 11, 0, 6], [500, 0, 1, 0, 0]),
    even("GRAIN PIANO", [PULSE, 0, 900, 0, 11, 0, 6], [650, 2, 1, 0, 0]),
    even("GRAIN NYLON", [PULSE, 0, 1500, 0, 10, 0, 8], [330, 2, 1, 0, 0]),
    even("GRAIN STEEL 12", [PULSE, 0, 600, 0, 10, 0, 9], [700, 4, 1, 0, 0]),
    even("GRAIN MARIMBA", [TRI, 0, 2048, 0, 9, 0, 5], [700, 0, 1, 0, 0]),
    even("GRAIN CLAV", [PULSE, 0, 400, 0, 9, 0, 2], [800, 6, 0, 1, 0]),
];

/// The patches that are sounds for the grains: beside the 44, each sets the seven grain
/// knobs (length in ms, grains a second, scatter in ms, place, scan, attack, detune), the
/// ONCE switch and the 8580. The only patches that touch the chip model or the grain
/// settings; none switches grains on. A struck sound (no sustain) has ONCE on: without
/// it a held key is a roll of strokes.
pub const GRAIN_SOUNDS: &[(&str, [i32; 8])] = &[
    ("GRAIN STRINGS", [750, 10, 400, 40, 10, 45, 14, 0]),
    ("GRAIN CELLO", [650, 10, 250, 45, 8, 40, 5, 0]),
    ("GRAIN BRASS", [450, 12, 200, 35, 10, 30, 7, 0]),
    // Strokes: the second number is the grains a key starts, the third the time they
    // are laid over.
    ("GRAIN FELT", [800, 3, 0, 0, 0, 1, 4, 1]),
    ("GRAIN PIANO", [800, 3, 0, 0, 0, 1, 5, 1]),
    ("GRAIN NYLON", [800, 2, 0, 0, 0, 1, 3, 1]),
    ("GRAIN STEEL 12", [800, 2, 15, 0, 0, 1, 8, 1]),
    ("GRAIN MARIMBA", [800, 1, 0, 0, 0, 1, 0, 1]),
    ("GRAIN CLAV", [800, 2, 0, 0, 0, 1, 3, 1]),
];

impl Factory {
    /// What a patch of [GRAIN_SOUNDS] sets beside the 44; nothing for the others.
    fn grain_sound(&self) -> impl Iterator<Item = (u32, i32)> {
        let grains = [params::GRAIN_LENGTH, params::GRAIN_DENSITY, params::GRAIN_SCATTER, params::GRAIN_PLACE, params::GRAIN_SCAN, params::GRAIN_ATTACK, params::GRAIN_DETUNE, params::GRAIN_ONCE];
        let sound = GRAIN_SOUNDS.iter().find(|(name, _)| *name == self.name).map(|(_, values)| *values);
        sound.into_iter().flat_map(move |values| grains.into_iter().zip(values).chain([(params::MODEL, 1)]))
    }

    /// The patch as (parameter index, plain value) pairs.
    pub fn plain(&self) -> impl Iterator<Item = (usize, i32)> + '_ {
        let filter = [params::CUTOFF, params::RESONANCE, params::LOW_PASS, params::BAND_PASS, params::HIGH_PASS];
        let modulation = [
            params::VIBRATO_RATE,
            params::VIBRATO_DEPTH,
            params::VIBRATO_DELAY,
            params::SWEEP_RATE,
            params::SWEEP_DEPTH,
            params::ARP,
            params::ARP_SPEED,
        ];
        let voices = self.voices.iter().enumerate().flat_map(|(voice, values)| {
            let base = VOICE_BASE * (voice as u32 + 1);
            // Offsets 0..=6 are V_WAVE..=V_RELEASE, in the order of the array. Every
            // factory patch sends all three voices through the filter.
            let [ring, sync] = self.carriers[voice];
            values.iter().enumerate().map(move |(offset, value)| (base + offset as u32, *value)).chain([(base + params::V_FILTER, 1), (base + params::V_RING, ring), (base + params::V_SYNC, sync)])
        });
        filter
            .into_iter()
            .zip(self.filter)
            .chain(modulation.into_iter().zip(self.modulation))
            .chain([(params::PITCH_SWEEP, self.sweep[0]), (params::PITCH_SWEEP_TIME, self.sweep[1])])
            .chain(voices)
            .chain(self.grain_sound())
            .filter_map(|(id, value)| Some((params::index_of(id)?, value)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_patch_sets_44_parameters_within_range() {
        for patch in FACTORY {
            let values: Vec<_> = patch.plain().collect();
            let grains = GRAIN_SOUNDS.iter().any(|(name, _)| *name == patch.name);
            assert_eq!(values.len(), if grains { 53 } else { 44 }, "{}", patch.name);
            for (index, value) in values {
                let def = params::def(index).unwrap();
                assert!(value >= def.min && value <= def.max, "{} {}", patch.name, def.title);
            }
        }
    }

    #[test]
    fn every_patch_sounds() {
        for patch in FACTORY {
            let mut plain = params::default_plain();
            patch.plain().for_each(|(index, value)| plain[index] = value);
            let mut player = crate::player::Player::new(44_100);
            player.set_plain(&plain);
            player.note(60, true);
            let mut out = vec![0.0f32; 22_050];
            player.render(&mut out);
            assert!(out.iter().any(|sample| sample.abs() > 0.02), "{}", patch.name);
        }
    }

    #[test]
    fn every_grain_sound_is_a_patch() {
        for (name, _) in GRAIN_SOUNDS {
            assert!(FACTORY.iter().any(|patch| patch.name == *name), "{name}");
        }
    }

    #[test]
    fn init_is_the_parameter_defaults() {
        for (index, value) in FACTORY[0].plain() {
            assert_eq!(value, params::def(index).unwrap().default);
        }
    }
}
