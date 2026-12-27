//! The saved state: what a DAW project stores for one instance.
//!
//! Layout, little-endian:
//!
//! | Bytes | Field                                              |
//! |-------|----------------------------------------------------|
//! | 4     | magic `USID`                                       |
//! | 2     | format version, currently 1                        |
//! | 2     | entry count                                        |
//! | 8 × n | entries: parameter ID (u32), plain value (i32)     |
//! | rest  | sections: tag (u32), byte length (u32), bytes      |
//!
//! Values are stored by parameter ID, in plain form. A state from an older build leaves
//! parameters it does not mention at their defaults; an ID this build does not know is
//! skipped. So adding a parameter does not need a new version. Bump the version only when
//! an existing ID's plain value changes meaning, and then convert old states on load.
//!
//! A state that is truncated, has the wrong magic or a newer version is rejected whole:
//! the instance keeps the settings it had. Never apply half a state.
//!
//! Data that is not a parameter goes after the entries as sections, each a tag (u32), a
//! byte length (u32) and that many bytes. A reader skips a tag it does not know by its
//! length, and takes a section that is cut short, or whose content it cannot read, as
//! absent: the parameters still load. So a later build can add sections without a new
//! version, and a project it saves still opens in an older build, with its parameters
//! and without the rest. The first published builds wrote no sections and ignore all
//! bytes after the entries.
//!
//! | Tag    | Content                                                         |
//! |--------|-----------------------------------------------------------------|
//! | `PROG` | the register program in use (`sid_params::program`), if any    |
//! | `NAME` | the sound's label (`sid_params::program::label`), if it has one |
//! | `GRAN` | the parameters the grains' note was captured with, as entries   |
//!
//! `GRAN` is written last: a published build reads a fixed number of bytes after the
//! entries, and what it knows comes first.
//!
//! Never change the meaning of version 1 once a build has been published.
//! Never make this build's reader reject bytes after the entries: published builds must
//! keep opening states that carry sections.

use std::ffi::c_void;

use vst3::ComRef;
use vst3::Steinberg::{kResultOk, IBStream, IBStreamTrait};

use sid_instrument::Program;
use sid_params::program;

use crate::params::{self, COUNT};

const MAGIC: [u8; 4] = *b"USID";
pub const VERSION: u16 = 1;
const HEADER: usize = 8;
const ENTRY: usize = 8;
/// The size of the parameters this build writes.
pub const ENCODED_LEN: usize = HEADER + ENTRY * COUNT;
const SECTION_HEADER: usize = 8;
const TAG_PROGRAM: u32 = u32::from_le_bytes(*b"PROG");
const TAG_NAME: u32 = u32::from_le_bytes(*b"NAME");
const TAG_GRAINS: u32 = u32::from_le_bytes(*b"GRAN");
/// The length with the longest program and no label.
const WITH_PROGRAM: usize = ENCODED_LEN + SECTION_HEADER + program::BYTES;
/// The most this build writes: the parameters, a program and a label.
const MAX_WRITTEN: usize = WITH_PROGRAM + SECTION_HEADER + program::LABEL_BYTES + SECTION_HEADER + ENTRY * COUNT;
/// Bytes read after the most entries a state may declare: room for sections.
const SECTION_ROOM: usize = 8192;
const _: () = assert!(SECTION_ROOM >= 2 * (SECTION_HEADER + program::BYTES) + SECTION_HEADER + program::LABEL_BYTES + 2 * (SECTION_HEADER + ENTRY * MAX_ENTRIES));

/// What a state holds.
#[derive(Debug, PartialEq)]
pub struct Loaded {
    pub plain: [i32; COUNT],
    pub program: Option<Program>,
    /// The sound's label ([program::label]); empty if the state has none.
    pub label: String,
    /// The parameters the grains' note was captured with ([decode_grains]), if it has them.
    pub grains: Option<[i32; COUNT]>,
}
/// The most entries a state may declare. Room for future parameters, small enough to read
/// into a stack buffer.
const MAX_ENTRIES: usize = 256;
const MAX_LEN: usize = HEADER + ENTRY * MAX_ENTRIES;

#[derive(Debug, PartialEq, Eq)]
pub enum StateError {
    /// Shorter than its header or its declared entries.
    Truncated,
    /// Not a state of this plugin.
    NotOurs,
    /// Written by a newer build with a format this one does not know.
    Unsupported(u16),
}

pub fn encode(plain: &[i32; COUNT]) -> [u8; ENCODED_LEN] {
    let mut out = [0u8; ENCODED_LEN];
    out[..4].copy_from_slice(&MAGIC);
    out[4..6].copy_from_slice(&VERSION.to_le_bytes());
    out[6..8].copy_from_slice(&(COUNT as u16).to_le_bytes());
    for (index, value) in plain.iter().enumerate() {
        let at = HEADER + ENTRY * index;
        let id = params::def(index).map_or(u32::MAX, |d| d.id);
        out[at..at + 4].copy_from_slice(&id.to_le_bytes());
        out[at + 4..at + 8].copy_from_slice(&value.to_le_bytes());
    }
    out
}

/// The plain values a state holds: defaults, overridden by every known ID in the state and
/// clamped to each parameter's range. Bytes after the declared entries are ignored.
pub fn decode(bytes: &[u8]) -> Result<[i32; COUNT], StateError> {
    if bytes.len() < HEADER {
        return Err(StateError::Truncated);
    }
    if bytes[..4] != MAGIC {
        return Err(StateError::NotOurs);
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version == 0 || version > VERSION {
        return Err(StateError::Unsupported(version));
    }
    let count = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
    let entries = bytes[HEADER..].chunks_exact(ENTRY);
    if count > MAX_ENTRIES || entries.len() < count {
        return Err(StateError::Truncated);
    }
    let mut plain = params::default_plain();
    // Not the default for a state without it: that project was made with notes as late as
    // the chip has them, and plays as it did.
    if let Some(index) = params::index_of(params::TIGHT) {
        plain[index] = 0;
    }
    for entry in entries.take(count) {
        let id = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
        let value = i32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
        if let Some(index) = params::index_of(id) {
            if let Some(def) = params::def(index) {
                plain[index] = value.clamp(def.min, def.max);
            }
        }
    }
    // The pitch wheel is a performance position, not part of a sound: a project saved
    // mid-bend must not reopen out of tune.
    if let Some(index) = params::index_of(params::PITCH_BEND) {
        plain[index] = 0;
    }
    Ok(plain)
}

/// The register program in a state's sections, if it has one this build can read. The
/// state itself must be one [decode] accepts.
pub fn decode_program(bytes: &[u8]) -> Option<Program> {
    let count = u16::from_le_bytes([*bytes.get(6)?, *bytes.get(7)?]) as usize;
    let mut rest = bytes.get(HEADER + ENTRY * count..)?;
    while rest.len() >= SECTION_HEADER {
        let tag = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
        let length = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
        let content = rest[SECTION_HEADER..].get(..length)?;
        if tag == TAG_PROGRAM {
            return program::decode(content);
        }
        rest = &rest[SECTION_HEADER + length..];
    }
    None
}

/// The label in a state's `NAME` section, for the editor to show: empty if there is none
/// or it is not text.
pub fn decode_label(bytes: &[u8]) -> String {
    let find = || -> Option<&[u8]> {
        let count = u16::from_le_bytes([*bytes.get(6)?, *bytes.get(7)?]) as usize;
        let mut rest = bytes.get(HEADER + ENTRY * count..)?;
        while rest.len() >= SECTION_HEADER {
            let tag = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
            let length = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
            let content = rest[SECTION_HEADER..].get(..length)?;
            if tag == TAG_NAME {
                return Some(content);
            }
            rest = &rest[SECTION_HEADER + length..];
        }
        None
    };
    let text = find().and_then(|content| std::str::from_utf8(&content[..content.len().min(program::LABEL_BYTES)]).ok()).unwrap_or("");
    text.chars().filter(|c| (' '..='~').contains(c) || *c == '\n').collect()
}

/// The parameters the grains' note was captured with, from a state's `GRAN` section: the
/// sound as it was when the note was captured, which the knobs may have left since. As
/// [decode] reads entries, over this build's defaults; an ID it does not know is skipped.
pub fn decode_grains(bytes: &[u8]) -> Option<[i32; COUNT]> {
    let count = u16::from_le_bytes([*bytes.get(6)?, *bytes.get(7)?]) as usize;
    let mut rest = bytes.get(HEADER + ENTRY * count..)?;
    while rest.len() >= SECTION_HEADER {
        let tag = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
        let length = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
        let content = rest[SECTION_HEADER..].get(..length)?;
        if tag == TAG_GRAINS {
            let mut plain = params::default_plain();
            for entry in content.chunks_exact(ENTRY) {
                let id = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
                let value = i32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
                if let Some((index, def)) = params::index_of(id).and_then(|index| Some((index, params::def(index)?))) {
                    plain[index] = value.clamp(def.min, def.max);
                }
            }
            return Some(plain);
        }
        rest = &rest[SECTION_HEADER + length..];
    }
    None
}

/// As [encode_labelled], with a `GRAN` section last where the grains' note was captured.
pub fn encode_full(plain: &[i32; COUNT], program: Option<&Program>, label: &str, grains: Option<&[i32; COUNT]>) -> ([u8; MAX_WRITTEN], usize) {
    let (mut out, mut length) = encode_labelled(plain, program, label);
    if let Some(captured) = grains {
        out[length..length + 4].copy_from_slice(&TAG_GRAINS.to_le_bytes());
        out[length + 4..length + 8].copy_from_slice(&((ENTRY * COUNT) as u32).to_le_bytes());
        // The entries of a state, without its header.
        out[length + SECTION_HEADER..length + SECTION_HEADER + ENTRY * COUNT].copy_from_slice(&encode(captured)[HEADER..]);
        length += SECTION_HEADER + ENTRY * COUNT;
    }
    (out, length)
}

/// The parameters and, after them, a section for the program if there is one. Returns
/// the bytes and how many of them count.
pub fn encode_all(plain: &[i32; COUNT], program: Option<&Program>) -> ([u8; MAX_WRITTEN], usize) {
    encode_labelled(plain, program, "")
}

/// As [encode_all], with a `NAME` section last if there is a label: a tune's instrument
/// has one with and without its program. A build that does not know the section skips it.
pub fn encode_labelled(plain: &[i32; COUNT], program: Option<&Program>, label: &str) -> ([u8; MAX_WRITTEN], usize) {
    let mut out = [0u8; MAX_WRITTEN];
    out[..ENCODED_LEN].copy_from_slice(&encode(plain));
    let mut length = ENCODED_LEN;
    if let Some(program) = program {
        out[ENCODED_LEN..ENCODED_LEN + 4].copy_from_slice(&TAG_PROGRAM.to_le_bytes());
        // A program of a format before 5 takes the bytes it always did.
        let bytes = program::encode(program);
        let count = program::written(&bytes);
        out[ENCODED_LEN + 4..ENCODED_LEN + 8].copy_from_slice(&(count as u32).to_le_bytes());
        out[ENCODED_LEN + SECTION_HEADER..ENCODED_LEN + SECTION_HEADER + count].copy_from_slice(&bytes[..count]);
        length = ENCODED_LEN + SECTION_HEADER + count;
    }
    let label = &label.as_bytes()[..label.len().min(program::LABEL_BYTES)];
    if label.is_empty() {
        return (out, length);
    }
    let text = length + SECTION_HEADER;
    out[length..length + 4].copy_from_slice(&TAG_NAME.to_le_bytes());
    out[length + 4..text].copy_from_slice(&(label.len() as u32).to_le_bytes());
    out[text..text + label.len()].copy_from_slice(label);
    (out, text + label.len())
}

/// Reads a state from a host stream. Not for the audio thread.
///
/// # Safety
/// `stream` must be null or a valid `IBStream`.
pub unsafe fn read(stream: *mut IBStream) -> Result<Loaded, StateError> {
    let Some(stream) = ComRef::from_raw(stream) else {
        return Err(StateError::Truncated);
    };
    const ROOM: usize = MAX_LEN + SECTION_ROOM;
    let mut buffer = [0u8; ROOM];
    let mut len = 0;
    // A stream may return less than asked for; read until it has no more.
    while len < ROOM {
        let mut got = 0;
        let result = stream.read(buffer[len..].as_mut_ptr() as *mut c_void, (ROOM - len) as i32, &mut got);
        if result != kResultOk || got <= 0 {
            break;
        }
        len += got as usize;
    }
    let bytes = &buffer[..len.min(ROOM)];
    let plain = decode(bytes)?;
    Ok(Loaded { plain, program: decode_program(bytes), label: decode_label(bytes), grains: decode_grains(bytes) })
}

/// Writes a state to a host stream. Returns false if the stream took less than all of it.
///
/// # Safety
/// `stream` must be null or a valid `IBStream`.
pub unsafe fn write(stream: *mut IBStream, plain: &[i32; COUNT], program: Option<&Program>, label: &str, grains: Option<&[i32; COUNT]>) -> bool {
    let Some(stream) = ComRef::from_raw(stream) else {
        return false;
    };
    let (mut bytes, length) = encode_full(plain, program, label, grains);
    let mut written = 0;
    let result = stream.write(bytes.as_mut_ptr() as *mut c_void, length as i32, &mut written);
    result == kResultOk && written as usize == length
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> [i32; COUNT] {
        let mut plain = params::default_plain();
        for (index, value) in plain.iter_mut().enumerate() {
            let def = params::def(index).unwrap();
            *value = def.min + (index as i32 * 7) % (def.steps() + 1);
        }
        // Not restored by decode, so the round trip holds only with the wheel centred.
        plain[params::index_of(params::PITCH_BEND).unwrap()] = 0;
        plain
    }

    #[test]
    fn round_trip() {
        let plain = sample();
        assert_eq!(decode(&encode(&plain)), Ok(plain));
    }

    #[test]
    fn rejects_truncated_foreign_and_newer_states() {
        let bytes = encode(&sample());
        for len in 0..ENCODED_LEN {
            assert_eq!(decode(&bytes[..len]), Err(StateError::Truncated), "length {len}");
        }
        let mut foreign = bytes;
        foreign[0] = b'X';
        assert_eq!(decode(&foreign), Err(StateError::NotOurs));
        let mut newer = bytes;
        newer[4] = 2;
        assert_eq!(decode(&newer), Err(StateError::Unsupported(2)));
        let mut zero = bytes;
        zero[4] = 0;
        assert_eq!(decode(&zero), Err(StateError::Unsupported(0)));
        let mut huge = bytes;
        huge[6..8].copy_from_slice(&u16::MAX.to_le_bytes());
        assert_eq!(decode(&huge), Err(StateError::Truncated));
    }

    #[test]
    fn older_and_future_builds_are_compatible() {
        // A state with one known entry, one unknown ID and an out-of-range value.
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        bytes.extend_from_slice(&3u16.to_le_bytes());
        for (id, value) in [(params::CUTOFF, 300i32), (987_654u32, 5), (params::RESONANCE, 99)] {
            bytes.extend_from_slice(&id.to_le_bytes());
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(b"trailing bytes are ignored");
        let plain = decode(&bytes).unwrap();
        let mut expected = params::default_plain();
        expected[params::index_of(params::CUTOFF).unwrap()] = 300;
        expected[params::index_of(params::RESONANCE).unwrap()] = 15;
        // Saved before the switch existed: off, though a new instance has it on.
        assert_eq!(expected[params::index_of(params::TIGHT).unwrap()], 1);
        expected[params::index_of(params::TIGHT).unwrap()] = 0;
        assert_eq!(plain, expected);
    }

    fn a_program() -> Program {
        use sid_instrument::{PitchProgram, PulseProgram};
        Program { wave: [(0x81, 1), (0x41, 2), (0x40, 1), (0x40, 1), (0x40, 1), (0x40, 1), (0x40, 1), (0x40, 1)], wave_len: 2, wave_loop: None, pulse: PulseProgram::Sweep { start: 0x800, delta: -75 }, pitch: PitchProgram::Arp { offsets: [0, 4, 7, 0, 0, 0, 0, 0], len: 3, ticks_per_step: 1 }, speed: sid_instrument::PROGRAM_SPEED_ONE, gate_ticks: 0, cut: None, ..program::NO_MORE }
    }

    #[test]
    fn a_program_rides_in_a_section() {
        let (plain, program) = (sample(), a_program());
        let (bytes, length) = encode_all(&plain, Some(&program));
        assert_eq!(length, ENCODED_LEN + SECTION_HEADER + program::FORMAT_4_BYTES);
        assert_eq!(decode(&bytes[..length]), Ok(plain));
        assert_eq!(decode_program(&bytes[..length]), Some(program));
        // Without one, the state is the bytes the first builds wrote.
        let (bytes, length) = encode_all(&plain, None);
        assert_eq!(bytes[..length], encode(&plain));
        assert_eq!(decode_program(&bytes[..length]), None);
    }

    /// The export writes a state into a REAPER project without this crate.
    #[test]
    fn the_exports_state_is_this_one() {
        let (plain, program) = (sample(), a_program());
        let (bytes, length) = encode_all(&plain, Some(&program));
        assert_eq!(sid_params::reaper::plugin_state(&plain, Some(&program)), &bytes[..length]);
        assert_eq!(sid_params::reaper::plugin_state(&plain, None), encode(&plain));
        // With a label: the same bytes again, and the label comes back whole.
        let label = program::label("lead", "A Tune's Title");
        let (bytes, length) = encode_labelled(&plain, Some(&program), &label);
        assert_eq!(sid_params::reaper::plugin_state_labelled(&plain, Some(&program), &label), &bytes[..length]);
        assert_eq!(decode_label(&bytes[..length]), "lead\nA Tune's Title");
        assert_eq!(decode_program(&bytes[..length]), Some(program));
        assert_eq!(decode_label(&encode(&plain)), "");
        // A tune's instrument played as its knobs: a label and no program.
        let (bytes, length) = encode_labelled(&plain, None, &label);
        assert_eq!(sid_params::reaper::plugin_state_labelled(&plain, None, &label), &bytes[..length]);
        assert_eq!(decode(&bytes[..length]), Ok(plain));
        assert_eq!(decode_label(&bytes[..length]), "lead\nA Tune's Title");
        assert_eq!(decode_program(&bytes[..length]), None);
        // A label is cut to what a state holds.
        let long = program::label(&"n".repeat(80), &"t".repeat(80));
        assert!(long.len() <= program::LABEL_BYTES);
        assert_eq!(encode_labelled(&plain, None, "").1, ENCODED_LEN);
    }

    #[test]
    fn a_program_of_format_5_is_saved_whole() {
        let (plain, mut program) = (sample(), a_program());
        (program.envelope[0], program.envelope_len) = ((4, 0x08F6), 1);
        (program.cutoff[0], program.cutoff[1], program.cutoff_len, program.cutoff_loop) = (1200, 900, 2, Some(0));
        let (bytes, length) = encode_labelled(&plain, Some(&program), "lead\nA Tune");
        assert_eq!(length, ENCODED_LEN + SECTION_HEADER + program::BYTES + SECTION_HEADER + 11);
        assert_eq!((decode(&bytes[..length]), decode_program(&bytes[..length]), decode_label(&bytes[..length])), (Ok(plain), Some(program), "lead\nA Tune".to_string()));
        assert_eq!(sid_params::reaper::plugin_state_labelled(&plain, Some(&program), "lead\nA Tune"), bytes[..length]);
    }

    #[test]
    fn sections_this_build_cannot_use_are_skipped() {
        let (plain, program) = (sample(), a_program());
        let (with_program, length) = encode_all(&plain, Some(&program));
        // An unknown section first, then the program.
        let mut bytes = with_program[..ENCODED_LEN].to_vec();
        bytes.extend_from_slice(b"WHAT");
        bytes.extend_from_slice(&5u32.to_le_bytes());
        bytes.extend_from_slice(b"12345");
        bytes.extend_from_slice(&with_program[ENCODED_LEN..length]);
        assert_eq!(decode(&bytes), Ok(plain));
        assert_eq!(decode_program(&bytes), Some(program));
        // A section cut short, a length that runs off the end, a program of a format
        // not known here: the parameters load, the program is absent.
        for cut in ENCODED_LEN..length {
            assert_eq!(decode(&with_program[..cut]), Ok(plain));
            assert_eq!(decode_program(&with_program[..cut]), None, "cut at {cut}");
        }
        let mut endless = with_program;
        endless[ENCODED_LEN + 4..ENCODED_LEN + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode_program(&endless[..length]), None);
        // Formats 3 to 5 are this build's; 6 is not known yet.
        let mut newer = with_program;
        newer[ENCODED_LEN + SECTION_HEADER] = 6;
        assert_eq!(decode(&newer[..length]), Ok(plain));
        assert_eq!(decode_program(&newer[..length]), None);
        // What a build before format 2 saved: a 40-byte section, format 1.
        let mut older = with_program[..ENCODED_LEN].to_vec();
        older.extend_from_slice(&TAG_PROGRAM.to_le_bytes());
        older.extend_from_slice(&(program::FORMAT_1_BYTES as u32).to_le_bytes());
        let mut section = program::encode(&program)[..program::FORMAT_1_BYTES].to_vec();
        section[0] = 1;
        section[38] = 0;
        section[39] = 0;
        older.extend_from_slice(&section);
        assert_eq!(decode(&older), Ok(plain));
        assert_eq!(decode_program(&older), Some(program));
    }
}
