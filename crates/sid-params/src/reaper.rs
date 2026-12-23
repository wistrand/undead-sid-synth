//! A tune's export as a REAPER project: one track per instrument, each with its notes
//! and an UndeadSID that already holds the instrument. Text out, no I/O.
//!
//! A REAPER project is a text file, but how it stores a plugin's state is not documented.
//! The block written here is copied from a project saved by REAPER 7.86 on Linux x64
//! with this plugin on a track (2026-12-13), byte for byte except for the state itself.
//! Not tried on Windows or macOS, and not with another REAPER version.
//!
//! The project holds data derived from the tune, like everything else in an export.

use sid_instrument::Program;

use crate::params::{self, COUNT};
use crate::program;

/// What REAPER writes to name this plugin: its display name, its file, and the class ID
/// with REAPER's own number for it in front. Never changes while the plugin ID does not.
const PLUGIN: &str = "<VST \"VST3i: UndeadSID (UndeadSID)\" UndeadSID.vst3 0 \"\" 678638472{00D94F8B429F1643AD13A2833C0DBEE0} \"\"";
const PLUGIN_NUMBER: u32 = 678_638_472;

/// The plugin's saved state for these parameter values and this program: the bytes
/// sid-vst3 writes in getState (its state.rs, where a test holds the two together).
pub fn plugin_state(plain: &[i32; COUNT], program: Option<&Program>) -> Vec<u8> {
    plugin_state_labelled(plain, program, "")
}

/// As [plugin_state], with the sound's label ([program::label]) for the editor to show.
pub fn plugin_state_labelled(plain: &[i32; COUNT], program: Option<&Program>, label: &str) -> Vec<u8> {
    let mut out = b"USID".to_vec();
    out.extend(1u16.to_le_bytes());
    out.extend((COUNT as u16).to_le_bytes());
    for (index, value) in plain.iter().enumerate() {
        out.extend(params::def(index).map_or(u32::MAX, |def| def.id).to_le_bytes());
        out.extend(value.to_le_bytes());
    }
    if let Some(program) = program {
        out.extend(b"PROG");
        let bytes = program::encode(program);
        let count = program::written(&bytes);
        out.extend((count as u32).to_le_bytes());
        out.extend(&bytes[..count]);
    }
    let label = &label.as_bytes()[..label.len().min(program::LABEL_BYTES)];
    if !label.is_empty() {
        out.extend(b"NAME");
        out.extend((label.len() as u32).to_le_bytes());
        out.extend(label);
    }
    out
}

pub fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for place in 0..4 {
            if place <= chunk.len() {
                out.push(DIGITS[(word >> (18 - 6 * place) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The lines between the plugin's line and its closing bracket: REAPER's header, the
/// plugin's state wrapped as REAPER wraps a VST3 state, and the (empty) preset name.
fn state_lines(state: &[u8]) -> Vec<String> {
    // The processor's state with its length and a 1, then the controller's: none.
    let mut body = Vec::with_capacity(state.len() + 16);
    body.extend((state.len() as u32).to_le_bytes());
    body.extend(1u32.to_le_bytes());
    body.extend(state);
    body.extend([0u8; 8]);
    // No inputs, two outputs, each on its own channel.
    let mut head = Vec::with_capacity(44);
    head.extend(PLUGIN_NUMBER.to_le_bytes());
    head.extend([0xEE, 0x5E, 0xED, 0xFE]);
    head.extend(0u32.to_le_bytes());
    head.extend(2u32.to_le_bytes());
    head.extend(1u64.to_le_bytes());
    head.extend(2u64.to_le_bytes());
    head.extend((body.len() as u32).to_le_bytes());
    head.extend(1u32.to_le_bytes());
    head.extend([0xFF, 0xFF, 0, 0]);
    let mut lines = vec![base64(&head)];
    lines.extend(body.chunks(96).map(base64));
    lines.push(base64(&[0u8; 6]));
    lines
}

/// The note events of a MIDI file's tracks, with what times them.
pub(crate) struct Notes {
    pub(crate) ticks_per_quarter: u16,
    pub(crate) micros_per_quarter: u32,
    /// Per track: tick, then status, key and velocity.
    pub(crate) tracks: Vec<Vec<(u64, [u8; 3])>>,
}

fn quantity(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for _ in 0..4 {
        let byte = *bytes.get(*at)?;
        *at += 1;
        value = value << 7 | (byte & 0x7F) as u64;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Reads a standard MIDI file as far as a project needs it: note-ons and note-offs per
/// track and the first tempo. None if the bytes are not one, or are timed in frames.
pub(crate) fn notes(midi: &[u8]) -> Option<Notes> {
    if midi.get(..4)? != b"MThd" {
        return None;
    }
    let long = |at: usize| Some(u32::from_be_bytes([*midi.get(at)?, *midi.get(at + 1)?, *midi.get(at + 2)?, *midi.get(at + 3)?]) as usize);
    let ticks_per_quarter = u16::from_be_bytes([*midi.get(12)?, *midi.get(13)?]);
    if ticks_per_quarter == 0 || ticks_per_quarter & 0x8000 != 0 {
        return None;
    }
    let mut found = Notes { ticks_per_quarter, micros_per_quarter: 0, tracks: Vec::new() };
    let mut at = 8usize.checked_add(long(4)?)?;
    while at < midi.len() {
        let length = long(at + 4)?;
        let body = midi.get(at + 8..(at + 8).checked_add(length)?)?;
        let is_track = &midi[at..at + 4] == b"MTrk";
        at += 8 + length;
        if !is_track {
            continue;
        }
        let (mut events, mut tick, mut status, mut within) = (Vec::new(), 0u64, 0u8, 0usize);
        while within < body.len() {
            tick += quantity(body, &mut within)?;
            let byte = *body.get(within)?;
            match byte {
                0xFF => {
                    let kind = *body.get(within + 1)?;
                    within += 2;
                    let length = quantity(body, &mut within)? as usize;
                    let data = body.get(within..within.checked_add(length)?)?;
                    within += length;
                    if kind == 0x51 && data.len() == 3 && found.micros_per_quarter == 0 {
                        found.micros_per_quarter = (data[0] as u32) << 16 | (data[1] as u32) << 8 | data[2] as u32;
                    }
                }
                0xF0 | 0xF7 => {
                    within += 1;
                    let length = quantity(body, &mut within)? as usize;
                    within = within.checked_add(length)?;
                }
                _ => {
                    if byte & 0x80 != 0 {
                        status = byte;
                        within += 1;
                    }
                    if status < 0x80 {
                        return None;
                    }
                    let size = if matches!(status & 0xF0, 0xC0 | 0xD0) { 1 } else { 2 };
                    let data = body.get(within..within + size)?;
                    within += size;
                    if matches!(status & 0xF0, 0x80 | 0x90) {
                        events.push((tick, [status, data[0], data[1]]));
                    }
                }
            }
        }
        found.tracks.push(events);
    }
    if found.micros_per_quarter == 0 {
        // What a MIDI file without a tempo means: 120 quarters a minute.
        found.micros_per_quarter = 500_000;
    }
    Some(found)
}

/// A name REAPER reads back as written, between double quotes.
fn name(text: &str) -> String {
    let kept: String = text.chars().map(|character| if character == '"' { '\'' } else if (' '..='~').contains(&character) { character } else { '?' }).collect();
    format!("\"{}\"", kept.trim())
}

/// One track of a project: its name and the plugin state it starts with.
pub struct ProjectTrack {
    pub name: String,
    pub state: Vec<u8>,
}

/// A track that plays a sound file lying beside the project, from the start.
pub struct AudioTrack<'a> {
    pub name: &'a str,
    /// The file's name, relative to the project.
    pub file: &'a str,
    pub seconds: f64,
}

/// The project: track N has the notes of the MIDI file's note track N (the file's first
/// track being its tempo track) in one item from the start, and the plugin with
/// tracks[N]'s state. The lines of note go into the project's notes. None if the MIDI
/// bytes are not what the export writes: a tempo track and one note track per entry.
/// The audio tracks follow the others.
pub fn project(midi: &[u8], seconds: f64, tracks: &[ProjectTrack], audio: &[AudioTrack], note: &[&str]) -> Option<String> {
    let found = notes(midi)?;
    if found.tracks.len() != tracks.len() + 1 {
        return None;
    }
    let ticks_per_second = found.ticks_per_quarter as f64 * 1_000_000.0 / found.micros_per_quarter as f64;
    let tempo = 60_000_000.0 / found.micros_per_quarter as f64;
    // Every item is as long as the tune's stretch, and at least as long as its notes.
    let last = found.tracks.iter().filter_map(|events| events.last()).map(|event| event.0).max().unwrap_or(0);
    let end = last.max((seconds.max(0.0) * ticks_per_second).ceil() as u64);
    let mut out = String::new();
    let mut say = |depth: usize, line: &str| {
        out.push_str(&"  ".repeat(depth));
        out.push_str(line);
        out.push('\n');
    };
    say(0, "<REAPER_PROJECT 0.1 \"7.0\" 0");
    say(1, "<NOTES 0 2");
    for line in note {
        say(2, &format!("|{}", line.replace(['\r', '\n'], " ")));
    }
    say(1, ">");
    say(1, &format!("TEMPO {tempo} 4 4"));
    for (track, events) in tracks.iter().zip(&found.tracks[1..]) {
        say(1, "<TRACK");
        say(2, &format!("NAME {}", name(&track.name)));
        say(2, "<FXCHAIN");
        say(3, "SHOW 0");
        say(3, "LASTSEL 0");
        say(3, "DOCKED 0");
        say(3, "BYPASS 0 0 0");
        say(3, PLUGIN);
        for line in state_lines(&track.state) {
            say(4, &line);
        }
        say(3, ">");
        say(2, ">");
        say(2, "<ITEM");
        say(3, "POSITION 0");
        say(3, &format!("LENGTH {}", end as f64 / ticks_per_second));
        say(3, "LOOP 0");
        say(3, &format!("NAME {}", name(&track.name)));
        say(3, "<SOURCE MIDI");
        say(4, &format!("HASDATA 1 {} QN", found.ticks_per_quarter));
        let mut tick = 0;
        for (at, [status, key, velocity]) in events {
            say(4, &format!("E {} {status:02x} {key:02x} {velocity:02x}", at - tick));
            tick = *at;
        }
        // REAPER ends a MIDI source with all notes off, which is also where it ends.
        say(4, &format!("E {} b0 7b 00", end - tick));
        say(3, ">");
        say(2, ">");
        say(1, ">");
    }
    // Inferred, not copied from a saved project: a wave source names its file.
    for track in audio {
        say(1, "<TRACK");
        say(2, &format!("NAME {}", name(track.name)));
        say(2, "<ITEM");
        say(3, "POSITION 0");
        say(3, &format!("LENGTH {}", track.seconds.max(0.0)));
        say(3, "LOOP 0");
        say(3, &format!("NAME {}", name(track.file)));
        say(3, "<SOURCE WAVE");
        say(4, &format!("FILE {}", name(track.file)));
        say(3, ">");
        say(2, ">");
        say(1, ">");
    }
    say(0, ">");
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_the_standard_one() {
        for (text, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(text.as_bytes()), coded);
        }
        assert_eq!(base64(&[0xFB, 0xFF, 0xBE]), "+/++");
    }

    #[test]
    fn the_state_block_is_what_reaper_saved() {
        // The header line of a project saved by REAPER 7.86 for a state of 376 bytes,
        // and how it broke the lines after it.
        let lines = state_lines(&[0u8; 376]);
        assert_eq!(lines[0], "iDNzKO5e7f4AAAAAAgAAAAEAAAAAAAAAAgAAAAAAAACIAQAAAQAAAP//AAA=");
        assert_eq!(lines.iter().map(String::len).collect::<Vec<_>>(), [60, 128, 128, 128, 128, 12, 8]);
        assert_eq!(&lines[1][..11], "eAEAAAEAAAA");
        assert_eq!(lines[6], "AAAAAAAA");
    }

    fn file() -> Vec<u8> {
        let mut midi = b"MThd".to_vec();
        midi.extend([0, 0, 0, 6, 0, 1, 0, 2, 0x03, 0xE8]);
        // A second a quarter, then one note of a second from the start.
        for body in [&[0x00, 0xFF, 0x51, 0x03, 0x0F, 0x42, 0x40, 0x00, 0xFF, 0x2F, 0x00][..], &[0x00, 0xFF, 0x03, 0x01, b'a', 0x00, 0x90, 0x3C, 0x64, 0x87, 0x68, 0x80, 0x3C, 0x00, 0x00, 0xFF, 0x2F, 0x00][..]] {
            midi.extend(b"MTrk");
            midi.extend((body.len() as u32).to_be_bytes());
            midi.extend(body);
        }
        midi
    }

    #[test]
    fn a_project_has_the_notes_and_the_plugin_of_each_track() {
        let tracks = [ProjectTrack { name: "bass \"1\"".to_string(), state: vec![0u8; 376] }];
        let audio = [AudioTrack { name: "samples", file: "samples.wav", seconds: 2.5 }];
        let text = project(&file(), 2.0, &tracks, &audio, &["a note"]).unwrap();
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        for wanted in ["TEMPO 60 4 4", "|a note", "NAME \"bass '1'\"", PLUGIN, "LENGTH 2", "HASDATA 1 1000 QN", "E 0 90 3c 64", "E 1000 80 3c 00", "E 1000 b0 7b 00", "NAME \"samples\"", "LENGTH 2.5", "<SOURCE WAVE", "FILE \"samples.wav\""] {
            assert!(lines.contains(&wanted), "{wanted} is missing from\n{text}");
        }
        // Every bracket that opens closes.
        assert_eq!(lines.iter().filter(|line| line.starts_with('<')).count(), lines.iter().filter(|line| **line == ">").count());
    }

    #[test]
    fn what_is_not_the_exports_midi_gives_no_project() {
        let one = [ProjectTrack { name: String::new(), state: Vec::new() }];
        assert!(project(b"hello", 1.0, &one, &[], &[]).is_none());
        assert!(project(&file(), 1.0, &[], &[], &[]).is_none());
        let whole = file();
        for cut in 0..whole.len() {
            let _ = project(&whole[..cut], 1.0, &one, &[], &[]);
        }
    }
}
