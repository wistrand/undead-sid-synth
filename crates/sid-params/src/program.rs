//! A register program outside the instrument: its bytes in a saved state, and the slot
//! that hands one to the audio thread.
//!
//! The byte layout is a contract: DAW projects store it. Never change the meaning of a
//! format once a build has been published; a new layout takes a new format number, and
//! a reader that does not know a format plays the patch without its program.
//!
//! Formats 3 and 4, [FORMAT_4_BYTES] long, little-endian:
//!
//! | Bytes    | Field                                                                  |
//! |----------|------------------------------------------------------------------------|
//! | 0        | format, 3 or 4                                                         |
//! | 1        | waveform steps in use, 1 to 8; in format 4 the high four bits are one more than the step the waveform goes back to after the last, 0 if the last is held |
//! | 2..18    | eight waveform steps: control bits, ticks                              |
//! | 18       | pulse: 0 knob, 1 fixed, 2 sweep, 3 swing, 4 wrap (format 4 only)       |
//! | 19       | gate ticks: after so many the program clears the gate; 0, it follows the note |
//! | 20..26   | pulse values, three u16: width or start or low; delta or high; delta   |
//! | 26       | pitch: 0 steady, 1 arpeggio, 2 fall, 3 vibrato, 4 table, 5 swell (format 4 only) |
//! | 27..36   | swell: delay, low (i8), high (i8), start, ticks; depth, growth (i16)   |
//! | 27       | arpeggio notes in use, 1 to 8                                          |
//! | 28..36   | arpeggio offsets (i8), or two i32: fall from, per tick; vibrato depth, period |
//! | 36       | arpeggio ticks per step                                                |
//! | 37       | cut: 0 none, else one more than the ticks after the note-off, at most 255 |
//! | 38..40   | speed (u16): program ticks per modulation tick in 1/256; 0 reads as 256 |
//! | 40       | table steps in use, 1 to 64                                            |
//! | 41       | table end: 0 hold, 1 loop, 2 slide                                     |
//! | 42..44   | loop: the step to go back to (u16); slide: register steps a tick (i16) |
//! | 44..46   | slide: ticks it lasts (u16), 0 for as long as the note is held         |
//! | 46..48   | cut: the envelope registers then (u16): attack, decay high; sustain, release low |
//! | 48..304  | 64 table steps of four bytes: kind (0 from the note in 1/256 semitone, 1 a frequency register value, 2 from the note in register steps (format 5 only)), zero, value (i16 or u16) |
//!
//! Bytes not named are zero. Bytes 40 to 45 and 48 to 303 mean something only for a table.
//!
//! Format 5 is [BYTES] long: the bytes of format 4 with format 5, then
//!
//! | Bytes    | Field                                                                  |
//! |----------|------------------------------------------------------------------------|
//! | 304      | envelope steps in use, 0 to 16                                         |
//! | 305      | cutoff steps in use, 0 to 64                                           |
//! | 306      | cutoff loop: 0 the last step is held, else one more than the step to go back to |
//! | 307      | more chords in use, 0 to 13, only with a pitch table                   |
//! | 308..372 | 16 envelope steps of four bytes: ticks since the note-on (u16), the envelope registers from then (u16, as the cut's) |
//! | 372..500 | 64 cutoff register values (u16), one a tick                            |
//!
//! With more chords in use the program is [BYTES] long, and after byte 503 come
//!
//! | Bytes      | Field                                                                |
//! |------------|----------------------------------------------------------------------|
//! | 512..1864  | 13 chords of 104 bytes: table steps in use, 1 to 24; table end, loop or slide value and slide ticks as bytes 41 to 45; two zero bytes; 24 table steps as those of bytes 48 to 303 |
//!
//! A note says which chord it plays: 0 is the table of bytes 40 to 303, 1 the first of
//! these.
//!
//! Format 5 is written only for a program that needs it, one with an envelope step, a
//! cutoff step, a table step in register steps or more chords: a build that knows no format 5 still
//! reads every other program, and plays one of format 5 without its program.
//!
//! Format 4 is written only for a program that needs it, one with a waveform loop, a wrap or a swell:
//! a build that knows no format 4 still reads every other program.
//!
//! Format 2 is the same layout with format 2 and neither gate ticks nor cut: bytes 19, 37,
//! 46 and 47 are not read. Format 1 is the first [FORMAT_1_BYTES] bytes of it with format
//! 1, no speed and no table. Both are still read; nothing writes them any more.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

use sid_instrument::{ChordTable, PitchProgram, PitchStep, Program, PulseProgram, TableEnd, PROGRAM_ARP_STEPS, PROGRAM_CHORDS, PROGRAM_CHORD_STEPS, PROGRAM_CUTOFF_STEPS, PROGRAM_ENVELOPE_STEPS, PROGRAM_PITCH_STEPS, PROGRAM_SPEED_ONE, PROGRAM_WAVE_STEPS};

/// The bytes of the longest program, one of format 5 with more chords, and what [encode]
/// returns. Any other is the first [FORMAT_5_BYTES] or [FORMAT_4_BYTES] of them: [written].
pub const BYTES: usize = CHORDS_AT + 8 + PROGRAM_CHORDS * CHORD_BYTES;
pub const FORMAT_5_BYTES: usize = 504;
pub const FORMAT_4_BYTES: usize = 304;
/// The most bytes a label takes in a saved state.
pub const LABEL_BYTES: usize = 64;

/// What a saved state says about which tune its sound came from, with or without a program, for the editor to show
/// when the project is opened again: the instrument's name and the tune's title, on two
/// lines, in printable ASCII, cut to [LABEL_BYTES]. Not read by anything that plays.
pub fn label(name: &str, title: &str) -> String {
    let clean = |text: &str, most: usize| -> String { text.trim().chars().take(most).map(|c| if (' '..='~').contains(&c) { c } else { '?' }).collect() };
    format!("{}\n{}", clean(name, 24), clean(title, LABEL_BYTES - 25))
}
pub const FORMAT_1_BYTES: usize = 40;
const FORMAT: u8 = 3;
/// The format of a program with a waveform loop, a pulse that wraps or a vibrato that grows.
const FORMAT_LOOPS: u8 = 4;
/// The format of a program with an envelope step, a cutoff step, a table step in register steps or more chords.
const FORMAT_MORE: u8 = 5;
/// Where the chords of a program with more than the one of its pitch table are.
const CHORDS_AT: usize = FORMAT_5_BYTES;
const CHORD_BYTES: usize = 8 + 4 * PROGRAM_CHORD_STEPS;
const MORE_AT: usize = FORMAT_4_BYTES;
const ENVELOPE_AT: usize = MORE_AT + 4;
const CUTOFF_AT: usize = ENVELOPE_AT + 4 * PROGRAM_ENVELOPE_STEPS;
/// The longest wait a cut can have: byte 37 holds one more.
const MAX_CUT_TICKS: u8 = 254;
const TABLE_AT: usize = 48;
const _: () = assert!(PROGRAM_WAVE_STEPS == 8 && PROGRAM_ARP_STEPS == 8 && PROGRAM_PITCH_STEPS == 64);
const _: () = assert!(TABLE_AT + 4 * PROGRAM_PITCH_STEPS == FORMAT_4_BYTES && BYTES % 8 == 0);
const _: () = assert!(PROGRAM_ENVELOPE_STEPS == 16 && PROGRAM_CUTOFF_STEPS == 64 && CUTOFF_AT + 2 * PROGRAM_CUTOFF_STEPS + 4 == FORMAT_5_BYTES);
const _: () = assert!(PROGRAM_CHORDS == 13 && PROGRAM_CHORD_STEPS == 24 && BYTES == 1864);

/// How many of the bytes [encode] returned are the program: what a saved state holds.
/// A program of a format before 5 is saved as long as it always was.
pub fn written(bytes: &[u8; BYTES]) -> usize {
    match bytes[0] {
        format if format >= FORMAT_MORE && bytes[MORE_AT + 3] > 0 => BYTES,
        format if format >= FORMAT_MORE => FORMAT_5_BYTES,
        _ => FORMAT_4_BYTES,
    }
}

fn step_bytes(step: PitchStep) -> (u8, u16) {
    match step {
        PitchStep::Offset(offset) => (0, offset as u16),
        PitchStep::Register(register) => (1, register),
        PitchStep::Units(units) => (2, units as u16),
    }
}

fn end_bytes(end: TableEnd, len: u8) -> (u8, u16, u16) {
    match end {
        TableEnd::Hold => (0, 0, 0),
        TableEnd::Loop(to) => (1, to.min(len - 1) as u16, 0),
        TableEnd::Slide { step, ticks } => (2, step as u16, ticks),
    }
}

/// A program with nothing in it, for what a format before 5 has no place for: no envelope
/// step and no cutoff step. Never played as it is.
pub const NO_MORE: Program = Program {
    wave: [(0, 0); PROGRAM_WAVE_STEPS],
    wave_len: 1,
    wave_loop: None,
    pulse: PulseProgram::Knob,
    pitch: PitchProgram::Steady,
    speed: PROGRAM_SPEED_ONE,
    gate_ticks: 0,
    cut: None,
    envelope: [(0, 0); PROGRAM_ENVELOPE_STEPS],
    envelope_len: 0,
    cutoff: [0; PROGRAM_CUTOFF_STEPS],
    cutoff_len: 0,
    cutoff_loop: None,
    chords: [ChordTable::NONE; PROGRAM_CHORDS],
    chords_len: 0,
};

pub fn encode(program: &Program) -> [u8; BYTES] {
    let mut out = [0u8; BYTES];
    let steps = program.wave_len.clamp(1, PROGRAM_WAVE_STEPS as u8);
    // A step there is none of is no loop: the instrument holds the last one.
    let back = program.wave_loop.filter(|&step| step < steps).map_or(0, |step| step + 1);
    let newer = back > 0 || matches!(program.pulse, PulseProgram::Wrap { .. }) || matches!(program.pitch, PitchProgram::Swell { .. });
    let envelope = (program.envelope_len as usize).min(PROGRAM_ENVELOPE_STEPS);
    let cutoff = (program.cutoff_len as usize).min(PROGRAM_CUTOFF_STEPS);
    let units = matches!(program.pitch, PitchProgram::Table { steps, len, .. } if steps.iter().take(len.clamp(1, PROGRAM_PITCH_STEPS as u8) as usize).any(|step| matches!(step, PitchStep::Units(_))));
    let chords = if matches!(program.pitch, PitchProgram::Table { .. }) { (program.chords_len as usize).min(PROGRAM_CHORDS) } else { 0 };
    out[0] = if chords > 0 || envelope > 0 || cutoff > 0 || units {
        FORMAT_MORE
    } else if newer {
        FORMAT_LOOPS
    } else {
        FORMAT
    };
    if chords > 0 {
        out[MORE_AT + 3] = chords as u8;
        for (index, chord) in program.chords.iter().take(chords).enumerate() {
            let at = CHORDS_AT + 8 + CHORD_BYTES * index;
            let len = chord.len.clamp(1, PROGRAM_CHORD_STEPS as u8);
            let (kind, first, second) = end_bytes(chord.end, len);
            (out[at], out[at + 1]) = (len, kind);
            out[at + 2..at + 4].copy_from_slice(&first.to_le_bytes());
            out[at + 4..at + 6].copy_from_slice(&second.to_le_bytes());
            // Steps past the count are not stored: equal programs give equal bytes.
            for (step, value) in chord.steps.iter().take(len as usize).enumerate() {
                let (kind, value) = step_bytes(*value);
                out[at + 8 + 4 * step] = kind;
                out[at + 10 + 4 * step..at + 12 + 4 * step].copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    if out[0] == FORMAT_MORE {
        out[MORE_AT] = envelope as u8;
        out[MORE_AT + 1] = cutoff as u8;
        // As the waveform's: a step there is none of is no loop.
        out[MORE_AT + 2] = program.cutoff_loop.filter(|&step| (step as usize) < cutoff).map_or(0, |step| step + 1);
        for (index, (ticks, registers)) in program.envelope.iter().take(envelope).enumerate() {
            let at = ENVELOPE_AT + 4 * index;
            out[at..at + 2].copy_from_slice(&ticks.to_le_bytes());
            out[at + 2..at + 4].copy_from_slice(&registers.to_le_bytes());
        }
        for (index, value) in program.cutoff.iter().take(cutoff).enumerate() {
            out[CUTOFF_AT + 2 * index..CUTOFF_AT + 2 * index + 2].copy_from_slice(&value.to_le_bytes());
        }
    }
    out[1] = steps | back << 4;
    for (index, (bits, ticks)) in program.wave.iter().enumerate() {
        out[2 + 2 * index] = *bits;
        out[3 + 2 * index] = *ticks;
    }
    let (kind, values): (u8, [u16; 3]) = match program.pulse {
        PulseProgram::Knob => (0, [0; 3]),
        PulseProgram::Fixed(width) => (1, [width, 0, 0]),
        PulseProgram::Sweep { start, delta } => (2, [start, delta as u16, 0]),
        PulseProgram::Swing { low, high, delta } => (3, [low, high, delta]),
        PulseProgram::Wrap { start, delta } => (4, [start, delta as u16, 0]),
    };
    out[18] = kind;
    for (index, value) in values.iter().enumerate() {
        out[20 + 2 * index..22 + 2 * index].copy_from_slice(&value.to_le_bytes());
    }
    out[38..40].copy_from_slice(&program.speed.to_le_bytes());
    out[19] = program.gate_ticks;
    if let Some((ticks, registers)) = program.cut {
        out[37] = ticks.min(MAX_CUT_TICKS) + 1;
        out[46..48].copy_from_slice(&registers.to_le_bytes());
    }
    match program.pitch {
        PitchProgram::Steady => {}
        PitchProgram::Arp { offsets, len, ticks_per_step } => {
            out[26] = 1;
            out[27] = len.clamp(1, PROGRAM_ARP_STEPS as u8);
            for (index, offset) in offsets.iter().enumerate() {
                out[28 + index] = *offset as u8;
            }
            out[36] = ticks_per_step;
        }
        PitchProgram::Fall { from, per_tick } => {
            out[26] = 2;
            out[28..32].copy_from_slice(&from.to_le_bytes());
            out[32..36].copy_from_slice(&per_tick.to_le_bytes());
        }
        PitchProgram::Vibrato { depth, period } => {
            out[26] = 3;
            out[28..32].copy_from_slice(&depth.to_le_bytes());
            out[32..36].copy_from_slice(&period.to_le_bytes());
        }
        PitchProgram::Table { steps, len, end } => {
            out[26] = 4;
            let len = len.clamp(1, PROGRAM_PITCH_STEPS as u8);
            out[40] = len;
            let (kind, first, second): (u8, u16, u16) = match end {
                TableEnd::Hold => (0, 0, 0),
                TableEnd::Loop(to) => (1, to.min(len - 1) as u16, 0),
                TableEnd::Slide { step, ticks } => (2, step as u16, ticks),
            };
            out[41] = kind;
            out[42..44].copy_from_slice(&first.to_le_bytes());
            out[44..46].copy_from_slice(&second.to_le_bytes());
            // Steps past `len` are not played and not stored: equal programs give equal bytes.
            for (index, step) in steps.iter().take(len as usize).enumerate() {
                let at = TABLE_AT + 4 * index;
                let (kind, value) = match *step {
                    PitchStep::Offset(offset) => (0, offset as u16),
                    PitchStep::Register(register) => (1, register),
                    PitchStep::Units(units) => (2, units as u16),
                };
                out[at] = kind;
                out[at + 2..at + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        PitchProgram::Swell { delay, low, high, start, depth, growth, ticks } => {
            out[26] = 5;
            out[27..32].copy_from_slice(&[delay, low as u8, high as u8, start, ticks]);
            out[32..34].copy_from_slice(&depth.to_le_bytes());
            out[34..36].copy_from_slice(&growth.to_le_bytes());
        }
    }
    out
}

/// The program in `bytes`, or None if they are too few for their format, of a format
/// this build does not know, or name a kind it does not know. Bytes after the format's
/// length are ignored.
pub fn decode(bytes: &[u8]) -> Option<Program> {
    let format = *bytes.first()?;
    let bytes = match format {
        1 => bytes.get(..FORMAT_1_BYTES)?,
        2 | 3 | FORMAT_LOOPS => bytes.get(..FORMAT_4_BYTES)?,
        FORMAT_MORE if *bytes.get(MORE_AT + 3)? > 0 => bytes.get(..BYTES)?,
        FORMAT_MORE => bytes.get(..FORMAT_5_BYTES)?,
        _ => return None,
    };
    let (wave_len, back) = if format >= FORMAT_LOOPS { (bytes[1] & 0x0F, bytes[1] >> 4) } else { (bytes[1], 0) };
    if !(1..=PROGRAM_WAVE_STEPS as u8).contains(&wave_len) || back > wave_len {
        return None;
    }
    let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let i32_at = |at: usize| i32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let pulse = match bytes[18] {
        0 => PulseProgram::Knob,
        1 => PulseProgram::Fixed(u16_at(20)),
        2 => PulseProgram::Sweep { start: u16_at(20), delta: u16_at(22) as i16 },
        3 => PulseProgram::Swing { low: u16_at(20), high: u16_at(22), delta: u16_at(24) },
        4 if format >= FORMAT_LOOPS => PulseProgram::Wrap { start: u16_at(20), delta: u16_at(22) as i16 },
        _ => return None,
    };
    let pitch = match bytes[26] {
        0 => PitchProgram::Steady,
        1 => PitchProgram::Arp { offsets: std::array::from_fn(|index| bytes[28 + index] as i8), len: bytes[27].clamp(1, PROGRAM_ARP_STEPS as u8), ticks_per_step: bytes[36] },
        2 => PitchProgram::Fall { from: i32_at(28), per_tick: i32_at(32) },
        3 => PitchProgram::Vibrato { depth: i32_at(28), period: i32_at(28 + 4) as u32 },
        4 if format >= 2 => {
            let len = bytes[40];
            if !(1..=PROGRAM_PITCH_STEPS as u8).contains(&len) {
                return None;
            }
            let end = match bytes[41] {
                0 => TableEnd::Hold,
                1 => TableEnd::Loop(u16_at(42).min(len as u16 - 1) as u8),
                2 => TableEnd::Slide { step: u16_at(42) as i16, ticks: u16_at(44) },
                _ => return None,
            };
            let mut steps = [PitchStep::Offset(0); PROGRAM_PITCH_STEPS];
            for (index, step) in steps.iter_mut().take(len as usize).enumerate() {
                let at = TABLE_AT + 4 * index;
                *step = match bytes[at] {
                    0 => PitchStep::Offset(u16_at(at + 2) as i16),
                    1 => PitchStep::Register(u16_at(at + 2)),
                    2 if format >= FORMAT_MORE => PitchStep::Units(u16_at(at + 2) as i16),
                    _ => return None,
                };
            }
            PitchProgram::Table { steps, len, end }
        }
        5 if format >= FORMAT_LOOPS => PitchProgram::Swell { delay: bytes[27], low: bytes[28] as i8, high: bytes[29] as i8, start: bytes[30], depth: u16_at(32) as i16, growth: u16_at(34) as i16, ticks: bytes[31] },
        _ => return None,
    };
    // Formats before 3 had neither: the gate follows the note and the patch's release runs.
    let (gate_ticks, cut) = match (format >= 3, bytes[37]) {
        (false, _) => (0, None),
        (true, 0) => (bytes[19], None),
        (true, after) => (bytes[19], Some((after - 1, u16_at(46)))),
    };
    let speed = match (format, u16_at(38)) {
        (1, _) | (_, 0) => PROGRAM_SPEED_ONE,
        (_, speed) => speed,
    };
    let mut program = Program { wave: std::array::from_fn(|index| (bytes[2 + 2 * index], bytes[3 + 2 * index])), wave_len, wave_loop: back.checked_sub(1), pulse, pitch, speed, gate_ticks, cut, ..NO_MORE };
    if format >= FORMAT_MORE {
        let (envelope, cutoff, back) = (bytes[MORE_AT], bytes[MORE_AT + 1], bytes[MORE_AT + 2]);
        if envelope as usize > PROGRAM_ENVELOPE_STEPS || cutoff as usize > PROGRAM_CUTOFF_STEPS || back > cutoff {
            return None;
        }
        for (index, step) in program.envelope.iter_mut().take(envelope as usize).enumerate() {
            *step = (u16_at(ENVELOPE_AT + 4 * index), u16_at(ENVELOPE_AT + 4 * index + 2));
        }
        for (index, value) in program.cutoff.iter_mut().take(cutoff as usize).enumerate() {
            *value = u16_at(CUTOFF_AT + 2 * index);
        }
        (program.envelope_len, program.cutoff_len, program.cutoff_loop) = (envelope, cutoff, back.checked_sub(1));
    }
    if format >= FORMAT_MORE && bytes[MORE_AT + 3] > 0 {
        let chords = bytes[MORE_AT + 3];
        if chords as usize > PROGRAM_CHORDS || !matches!(program.pitch, PitchProgram::Table { .. }) {
            return None;
        }
        for (index, chord) in program.chords.iter_mut().take(chords as usize).enumerate() {
            let at = CHORDS_AT + 8 + CHORD_BYTES * index;
            let len = bytes[at];
            if !(1..=PROGRAM_CHORD_STEPS as u8).contains(&len) {
                return None;
            }
            chord.len = len;
            chord.end = match bytes[at + 1] {
                0 => TableEnd::Hold,
                1 => TableEnd::Loop(u16_at(at + 2).min(len as u16 - 1) as u8),
                2 => TableEnd::Slide { step: u16_at(at + 2) as i16, ticks: u16_at(at + 4) },
                _ => return None,
            };
            for (step, to) in chord.steps.iter_mut().take(len as usize).enumerate() {
                let value = u16_at(at + 10 + 4 * step);
                *to = match bytes[at + 8 + 4 * step] {
                    0 => PitchStep::Offset(value as i16),
                    1 => PitchStep::Register(value),
                    2 => PitchStep::Units(value as i16),
                    _ => return None,
                };
            }
        }
        program.chords_len = chords;
    }
    Some(program)
}

const WORDS: usize = BYTES / 8;

/// Where the program in use is kept: written by the editor and by a state load, read by
/// the audio thread and by a state save. Reading never waits and never allocates.
pub struct Slot {
    /// One writer at a time. Never taken by a reader.
    writers: Mutex<()>,
    /// Odd while a write is under way; two more after each write.
    sequence: AtomicU32,
    /// Whether there is a program at all, then its bytes.
    present: AtomicU64,
    words: [AtomicU64; WORDS],
    /// The sound's [label]. Never touched by the audio thread.
    label: Mutex<String>,
}

impl Slot {
    pub fn new() -> Slot {
        Slot { writers: Mutex::new(()), sequence: AtomicU32::new(0), present: AtomicU64::new(0), words: std::array::from_fn(|_| AtomicU64::new(0)), label: Mutex::new(String::new()) }
    }

    /// Not for the audio thread.
    pub fn set_label(&self, label: &str) {
        let mut held = self.label.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        held.clear();
        held.push_str(label);
    }

    /// Not for the audio thread.
    pub fn label(&self) -> String {
        self.label.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// Not for the audio thread: it may wait for another writer.
    pub fn set(&self, program: Option<Program>) {
        let _writer = self.writers.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.sequence.fetch_add(1, Ordering::SeqCst);
        self.present.store(program.is_some() as u64, Ordering::SeqCst);
        if let Some(program) = program {
            for (word, bytes) in self.words.iter().zip(encode(&program).chunks_exact(8)) {
                word.store(u64::from_le_bytes(bytes.try_into().unwrap_or([0; 8])), Ordering::SeqCst);
            }
        }
        self.sequence.fetch_add(1, Ordering::SeqCst);
    }

    /// The count of writes so far, odd while one is under way. For the audio thread to
    /// see cheaply that nothing changed: one load, where [Slot::read] is one per word.
    pub fn written(&self) -> u32 {
        self.sequence.load(Ordering::SeqCst)
    }

    /// The program and the count of writes it came with, or None if a write was under
    /// way: try again later. For the audio thread.
    pub fn read(&self) -> Option<(u32, Option<Program>)> {
        let before = self.sequence.load(Ordering::SeqCst);
        if before & 1 != 0 {
            return None;
        }
        let present = self.present.load(Ordering::SeqCst) != 0;
        let mut bytes = [0u8; BYTES];
        for (word, out) in self.words.iter().zip(bytes.chunks_exact_mut(8)) {
            out.copy_from_slice(&word.load(Ordering::SeqCst).to_le_bytes());
        }
        if self.sequence.load(Ordering::SeqCst) != before {
            return None;
        }
        Some((before, if present { decode(&bytes) } else { None }))
    }

    /// The program, waiting out a write. Not for the audio thread.
    pub fn get(&self) -> Option<Program> {
        loop {
            if let Some((_, program)) = self.read() {
                return program;
            }
            std::thread::yield_now();
        }
    }
}

impl Default for Slot {
    fn default() -> Self {
        Slot::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(steps: &[PitchStep], end: TableEnd) -> PitchProgram {
        let mut all = [PitchStep::Offset(0); PROGRAM_PITCH_STEPS];
        all[..steps.len()].copy_from_slice(steps);
        PitchProgram::Table { steps: all, len: steps.len() as u8, end }
    }

    fn samples() -> Vec<Program> {
        let wave = [(0x81, 1), (0x41, 2), (0x40, 3), (0x11, 4), (0x21, 5), (0x15, 6), (0x43, 7), (0x80, 255)];
        vec![
            Program { wave, wave_len: 8, wave_loop: None, pulse: PulseProgram::Knob, pitch: PitchProgram::Steady, speed: sid_instrument::PROGRAM_SPEED_ONE, gate_ticks: 0, cut: None, ..NO_MORE },
            Program { wave, wave_len: 1, wave_loop: None, pulse: PulseProgram::Fixed(0x0FFF), pitch: PitchProgram::Arp { offsets: [0, 4, 7, 12, -12, -1, 127, -128], len: 5, ticks_per_step: 3 }, speed: sid_instrument::PROGRAM_SPEED_ONE, gate_ticks: 0, cut: None, ..NO_MORE },
            Program { wave, wave_len: 3, wave_loop: None, pulse: PulseProgram::Sweep { start: 0x800, delta: -75 }, pitch: PitchProgram::Fall { from: 42 * 256, per_tick: 973 }, speed: sid_instrument::PROGRAM_SPEED_ONE, gate_ticks: 0, cut: None, ..NO_MORE },
            Program { wave, wave_len: 2, wave_loop: None, pulse: PulseProgram::Swing { low: 0x200, high: 0xE00, delta: 40 }, pitch: PitchProgram::Vibrato { depth: -51, period: 16 }, speed: sid_instrument::PROGRAM_SPEED_ONE, gate_ticks: 0, cut: None, ..NO_MORE },
            Program { wave, wave_len: 2, wave_loop: None, pulse: PulseProgram::Knob, pitch: table(&[PitchStep::Offset(0), PitchStep::Offset(-3072), PitchStep::Register(0xFFFF), PitchStep::Offset(i16::MAX)], TableEnd::Loop(1)), speed: 512, gate_ticks: 0, cut: None, ..NO_MORE },
            Program { wave, wave_len: 4, wave_loop: None, pulse: PulseProgram::Fixed(0x800), pitch: table(&[PitchStep::Register(0x1234)], TableEnd::Hold), speed: 16, gate_ticks: 0, cut: None, ..NO_MORE },
            Program { wave, wave_len: 1, wave_loop: None, pulse: PulseProgram::Knob, pitch: table(&[PitchStep::Offset(i16::MIN); PROGRAM_PITCH_STEPS], TableEnd::Slide { step: -300, ticks: 0 }), speed: 4096, gate_ticks: 0, cut: None, ..NO_MORE },
            Program { wave, wave_len: 1, wave_loop: None, pulse: PulseProgram::Knob, pitch: table(&[PitchStep::Offset(1), PitchStep::Offset(2)], TableEnd::Slide { step: i16::MAX, ticks: u16::MAX }), speed: 300, gate_ticks: 0, cut: None, ..NO_MORE },
            Program { wave, wave_len: 3, wave_loop: None, pulse: PulseProgram::Knob, pitch: PitchProgram::Steady, speed: sid_instrument::PROGRAM_SPEED_ONE, gate_ticks: 1, cut: Some((0, 0)), ..NO_MORE },
            Program { wave, wave_len: 2, wave_loop: None, pulse: PulseProgram::Fixed(0x400), pitch: table(&[PitchStep::Register(0x2000), PitchStep::Offset(0)], TableEnd::Hold), speed: 512, gate_ticks: 255, cut: Some((254, 0xA9F8)), ..NO_MORE },
        ]
    }

    #[test]
    fn round_trip() {
        for program in samples() {
            assert_eq!(decode(&encode(&program)), Some(program));
        }
    }

    #[test]
    fn unknown_or_short_bytes_are_no_program() {
        let bytes = encode(&samples()[1]);
        for len in 0..FORMAT_4_BYTES {
            assert_eq!(decode(&bytes[..len]), None, "length {len}");
        }
        assert_eq!((written(&bytes), decode(&bytes[..FORMAT_4_BYTES])), (FORMAT_4_BYTES, Some(samples()[1])));
        // Byte 26 = 4 is a table, which these bytes have no steps for (byte 40 is 0).
        for (at, value) in [(0, 6u8), (0, 0), (1, 0), (1, 9), (18, 4), (26, 4), (26, 5)] {
            let mut changed = bytes;
            changed[at] = value;
            assert_eq!(decode(&changed), None, "byte {at} = {value}");
        }
        let mut longer = bytes.to_vec();
        longer.extend_from_slice(b"later fields");
        assert_eq!(decode(&longer), Some(samples()[1]));
    }

    #[test]
    fn a_table_that_names_what_it_cannot_hold_is_no_program() {
        let bytes = encode(&samples()[4]);
        for (at, value) in [(40, 0u8), (40, 65), (41, 3), (TABLE_AT, 2), (TABLE_AT + 12, 9)] {
            let mut changed = bytes;
            changed[at] = value;
            assert_eq!(decode(&changed), None, "byte {at} = {value}");
        }
        // A loop to a step past the end goes to the last step; a step past the length is not read.
        let mut far = bytes;
        far[42] = 200;
        assert_eq!(decode(&far).map(|program| program.pitch), Some(table(&[PitchStep::Offset(0), PitchStep::Offset(-3072), PitchStep::Register(0xFFFF), PitchStep::Offset(i16::MAX)], TableEnd::Loop(3))));
        let mut beyond = bytes;
        beyond[TABLE_AT + 16] = 7;
        assert_eq!(decode(&beyond), Some(samples()[4]));
    }

    #[test]
    fn format_1_is_still_read() {
        // What a build before format 2 wrote: 40 bytes, format 1, no speed, no table.
        for program in &samples()[..4] {
            let mut old = encode(program)[..FORMAT_1_BYTES].to_vec();
            old[0] = 1;
            old[38] = 0;
            old[39] = 0;
            assert_eq!(decode(&old), Some(*program));
            assert_eq!(decode(&old[..FORMAT_1_BYTES - 1]), None);
        }
        // Format 1 had no table: kind 4 in it is unknown.
        let mut old = encode(&samples()[4])[..FORMAT_1_BYTES].to_vec();
        old[0] = 1;
        assert_eq!(decode(&old), None);
        // A speed of 0 reads as one tick a tick.
        let mut zero = encode(&samples()[0]);
        zero[38] = 0;
        zero[39] = 0;
        assert_eq!(decode(&zero).map(|program| program.speed), Some(PROGRAM_SPEED_ONE));
    }

    #[test]
    fn only_a_program_that_loops_wraps_or_swells_takes_format_4() {
        assert!(samples().iter().all(|program| encode(program)[0] == 3));
        let looped = Program { wave_len: 3, wave_loop: Some(1), ..samples()[0] };
        let first = Program { wave_len: 8, wave_loop: Some(0), ..samples()[0] };
        let last = Program { wave_len: 8, wave_loop: Some(7), ..samples()[0] };
        let wrapped = Program { pulse: PulseProgram::Wrap { start: 0x0D00, delta: -40 }, ..samples()[0] };
        let swell = Program { pitch: PitchProgram::Swell { delay: 12, low: -128, high: 127, start: 255, depth: -300, growth: i16::MAX, ticks: 200 }, ..samples()[0] };
        for program in [looped, first, last, wrapped, Program { pulse: wrapped.pulse, ..looped }, swell, Program { pitch: swell.pitch, ..looped }] {
            let bytes = encode(&program);
            assert_eq!((bytes[0], decode(&bytes)), (4, Some(program)));
            // What format 3 could not say is not read as format 3.
            let mut old = bytes;
            old[0] = 3;
            assert_eq!(decode(&old), None);
        }
        // A loop to a step there is none of is the last one held, in the older format.
        let past = Program { wave_len: 3, wave_loop: Some(3), ..samples()[0] };
        assert_eq!((encode(&past)[0], decode(&encode(&past))), (3, Some(Program { wave_loop: None, ..past })));
        let mut wrong = encode(&looped);
        wrong[1] = 3 | 5 << 4;
        assert_eq!(decode(&wrong), None);
    }

    #[test]
    fn only_a_program_with_an_envelope_a_cutoff_or_register_steps_takes_format_5() {
        let mut drum = samples()[9];
        (drum.envelope[0], drum.envelope[1], drum.envelope_len) = ((4, 0x08F6), (u16::MAX, 0xFFFF), 2);
        let mut wah = Program { wave_len: 3, wave_loop: Some(1), ..samples()[0] };
        wah.cutoff = std::array::from_fn(|index| 2047 - 30 * index as u16);
        (wah.cutoff_len, wah.cutoff_loop) = (64, Some(63));
        let held = Program { cutoff_len: 1, cutoff_loop: None, ..wah };
        let wobble = Program { pitch: table(&[PitchStep::Units(0), PitchStep::Units(i16::MIN), PitchStep::Units(i16::MAX), PitchStep::Offset(-5), PitchStep::Register(9)], TableEnd::Loop(1)), ..samples()[0] };
        let all = Program { pitch: wobble.pitch, envelope: drum.envelope, envelope_len: 16, ..wah };
        for program in [drum, wah, wobble, all] {
            let bytes = encode(&program);
            assert_eq!((bytes[0], written(&bytes), decode(&bytes)), (5, FORMAT_5_BYTES, Some(program)));
            // Not read as an older format, and not from fewer bytes.
            let mut old = bytes;
            old[0] = 4;
            assert_ne!(decode(&old), Some(program));
            assert_eq!(decode(&bytes[..FORMAT_5_BYTES - 1]), None);
        }
        // Steps past the count are not stored: equal programs give equal bytes.
        assert_eq!(decode(&encode(&held)), Some(Program { cutoff: std::array::from_fn(|index| if index == 0 { 2047 } else { 0 }), ..held }));
        // A register step in an older format is unknown.
        let mut old = encode(&wobble);
        old[0] = 4;
        assert_eq!(decode(&old), None);
        // Counts and a loop that name what there is none of are no program.
        for (at, value) in [(MORE_AT, 17u8), (MORE_AT + 1, 65), (MORE_AT + 2, 65)] {
            let mut wrong = encode(&all);
            wrong[at] = value;
            assert_eq!(decode(&wrong), None, "byte {at} = {value}");
        }
        // A cutoff loop to a step there is none of is the last one held.
        let past = Program { cutoff_len: 3, cutoff_loop: Some(3), ..wah };
        assert_eq!(decode(&encode(&past)).map(|program| program.cutoff_loop), Some(None));
    }

    #[test]
    fn a_program_with_more_chords_is_format_5_and_longer() {
        let major = table(&[PitchStep::Offset(0), PitchStep::Offset(1024), PitchStep::Offset(1792)], TableEnd::Loop(0));
        let mut arp = Program { pitch: major, ..samples()[0] };
        assert_eq!(encode(&arp)[0], 3);
        let chord = |steps: &[PitchStep], end: TableEnd| {
            let mut all = ChordTable::NONE;
            all.steps[..steps.len()].copy_from_slice(steps);
            ChordTable { len: steps.len() as u8, end, ..all }
        };
        arp.chords[0] = chord(&[PitchStep::Offset(0), PitchStep::Offset(768), PitchStep::Offset(1792)], TableEnd::Loop(1));
        arp.chords[1] = chord(&[PitchStep::Units(i16::MIN), PitchStep::Register(0xFFFF)], TableEnd::Slide { step: -3, ticks: 9 });
        arp.chords[12] = chord(&[PitchStep::Offset(i16::MAX); PROGRAM_CHORD_STEPS], TableEnd::Hold);
        for count in [1u8, 2, 13] {
            // Chords past the count are not stored.
            let mut program = Program { chords_len: count, ..arp };
            let bytes = encode(&program);
            program.chords.iter_mut().skip(count as usize).for_each(|chord| *chord = ChordTable::NONE);
            assert_eq!((bytes[0], written(&bytes), decode(&bytes)), (5, BYTES, Some(program)), "{count} chords");
            assert_eq!(decode(&bytes[..BYTES - 1]), None);
        }
        // With what format 5 holds too.
        let mut all = Program { chords_len: 2, envelope_len: 1, cutoff_len: 2, ..arp };
        (all.envelope[0], all.cutoff[0], all.cutoff[1]) = ((3, 0x08F6), 900, 1200);
        all.chords.iter_mut().skip(2).for_each(|chord| *chord = ChordTable::NONE);
        assert_eq!(decode(&encode(&all)), Some(all));
        // Chords without a pitch table are not written; counts that name what there is none of are no program.
        assert_eq!(encode(&Program { pitch: PitchProgram::Steady, chords_len: 2, ..arp })[0], 3);
        for (at, value) in [(MORE_AT + 3, 14u8), (CHORDS_AT + 8, 0), (CHORDS_AT + 8, 25), (CHORDS_AT + 9, 3), (CHORDS_AT + 16, 3)] {
            let mut wrong = encode(&Program { chords_len: 1, ..arp });
            wrong[at] = value;
            assert_eq!(decode(&wrong), None, "byte {at} = {value}");
        }
    }

    #[test]
    fn format_2_is_still_read_without_gate_ticks_or_cut() {
        // What a build before format 3 wrote: the same bytes with format 2, and zero
        // where the gate ticks and the cut now are.
        for program in &samples()[..8] {
            let mut old = encode(program);
            old[0] = 2;
            assert_eq!(decode(&old), Some(*program));
        }
        // Whatever is in those bytes of a format 2 program is not read.
        let mut old = encode(&samples()[9]);
        old[0] = 2;
        assert_eq!(decode(&old), Some(Program { gate_ticks: 0, cut: None, ..samples()[9] }));
        // A cut waits 254 ticks at most.
        let long = Program { cut: Some((255, 7)), ..samples()[0] };
        assert_eq!(decode(&encode(&long)).and_then(|program| program.cut), Some((254, 7)));
    }

    #[test]
    fn slot_hands_over_what_was_set() {
        let slot = Slot::new();
        assert_eq!(slot.read(), Some((0, None)));
        for program in samples() {
            slot.set(Some(program));
            assert_eq!(slot.get(), Some(program));
        }
        let (count, _) = slot.read().unwrap();
        slot.set(None);
        assert_eq!(slot.read(), Some((count + 2, None)));
    }
}
