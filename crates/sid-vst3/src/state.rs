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
//! | rest  | reserved for sections, none written yet            |
//!
//! Values are stored by parameter ID, in plain form. A state from an older build leaves
//! parameters it does not mention at their defaults; an ID this build does not know is
//! skipped. So adding a parameter does not need a new version. Bump the version only when
//! an existing ID's plain value changes meaning, and then convert old states on load.
//!
//! A state that is truncated, has the wrong magic or a newer version is rejected whole:
//! the instance keeps the settings it had. Never apply half a state.
//!
//! Data that is not a parameter (a loaded register-program patch, for example) goes
//! after the entries as sections, each a tag (u32), a byte length (u32) and that many
//! bytes. A reader skips a tag it does not know by its length, and this build skips them
//! all: it reads at most `MAX_LEN` bytes and ignores what follows the entries, which the
//! tests hold it to. So a later build can add sections without a new version, and a
//! project it saves still opens in this build, with its parameters and without the rest.
//!
//! Never change the meaning of version 1 once a build has been published.
//! Never make this build's reader reject bytes after the entries: published builds must
//! keep opening states that carry sections.

use std::ffi::c_void;

use vst3::ComRef;
use vst3::Steinberg::{kResultOk, IBStream, IBStreamTrait};

use crate::params::{self, COUNT};

const MAGIC: [u8; 4] = *b"USID";
pub const VERSION: u16 = 1;
const HEADER: usize = 8;
const ENTRY: usize = 8;
/// The size this build writes.
pub const ENCODED_LEN: usize = HEADER + ENTRY * COUNT;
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

/// Reads a state from a host stream. Not for the audio thread.
///
/// # Safety
/// `stream` must be null or a valid `IBStream`.
pub unsafe fn read(stream: *mut IBStream) -> Result<[i32; COUNT], StateError> {
    let Some(stream) = ComRef::from_raw(stream) else {
        return Err(StateError::Truncated);
    };
    let mut buffer = [0u8; MAX_LEN];
    let mut len = 0;
    // A stream may return less than asked for; read until it has no more.
    while len < MAX_LEN {
        let mut got = 0;
        let result = stream.read(buffer[len..].as_mut_ptr() as *mut c_void, (MAX_LEN - len) as i32, &mut got);
        if result != kResultOk || got <= 0 {
            break;
        }
        len += got as usize;
    }
    decode(&buffer[..len.min(MAX_LEN)])
}

/// Writes a state to a host stream. Returns false if the stream took less than all of it.
///
/// # Safety
/// `stream` must be null or a valid `IBStream`.
pub unsafe fn write(stream: *mut IBStream, plain: &[i32; COUNT]) -> bool {
    let Some(stream) = ComRef::from_raw(stream) else {
        return false;
    };
    let mut bytes = encode(plain);
    let mut written = 0;
    let result = stream.write(bytes.as_mut_ptr() as *mut c_void, ENCODED_LEN as i32, &mut written);
    result == kResultOk && written as usize == ENCODED_LEN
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
        assert_eq!(plain, expected);
    }
}
