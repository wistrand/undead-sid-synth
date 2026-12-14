//! A tune's export as an Ableton Live set: every track of the MIDI file with its notes in
//! one arrangement clip and the plugin holding the track's instrument.
//!
//! Live's set format is not documented. The pieces in `ableton/` are cut from one set
//! saved by Live 12.4.25b3 on macOS with UndeadSID on a MIDI track (2026-12-14): the
//! set's head, one MIDI track, one clip, one entry of the plugin's parameter list, and
//! the rest (return tracks, main track, everything after). Notes, the plugin's state,
//! names, the tempo and Live's own numbering are filled in where the pieces say `@KEY@`.
//! Live 12.4.25b3 opens a set written here (2026-12-14); no other version was tried.

use std::collections::BTreeMap;

use crate::params::{self, COUNT};
use crate::reaper;
use crate::zip::crc32;

const HEAD: &str = include_str!("ableton/head.xml");
const TRACK: &str = include_str!("ableton/track.xml");
const CLIP: &str = include_str!("ableton/clip.xml");
const PARAM: &str = include_str!("ableton/param.xml");
const PARAM_EMPTY: &str = include_str!("ableton/param_empty.xml");
const TAIL: &str = include_str!("ableton/tail.xml");

/// Live numbers everything that can be automated or pointed at, and no number may occur
/// twice in a set. The fixed pieces use numbers up to 22191; tracks count on from here.
const FIRST_NUMBER: u32 = 30_000;
/// Numbers a track's piece asks for (`@P0@` up to this).
const TRACK_NUMBERS: u32 = 166;
/// Live keeps this many parameter entries per plugin, the unused ones empty.
const PARAM_SLOTS: usize = 128;
/// Numbers one track takes: its own and two per parameter entry.
const STRIDE: u32 = TRACK_NUMBERS + 2 * PARAM_SLOTS as u32;
/// The first track's ID; the saved set's own tracks stay below it.
const FIRST_TRACK: usize = 20;
/// The tempo range Live takes.
const TEMPO: (f64, f64) = (20.0, 999.0);

/// One track of a set: its name and the plugin it starts with, as the saved state and as
/// the parameter values Live lists beside it.
pub struct SetTrack {
    pub name: String,
    pub state: Vec<u8>,
    pub plain: [i32; COUNT],
}

/// Fills a piece: every `@KEY@` is replaced by what `value` writes for KEY.
fn fill(piece: &str, out: &mut String, mut value: impl FnMut(&str, &mut String)) {
    let mut rest = piece;
    while let Some(at) = rest.find('@') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let Some(end) = after.find('@') else {
            out.push_str(&rest[at..]);
            return;
        };
        value(&after[..end], out);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
}

/// Text for an XML attribute: printable ASCII, the rest as a question mark.
fn attribute(text: &str) -> String {
    let mut out = String::new();
    for character in text.trim().chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '@' => out.push('?'),
            ' '..='~' => out.push(character),
            _ => out.push('?'),
        }
    }
    out
}

/// The state as Live writes it: capital hex, 40 bytes a line.
fn hex(state: &[u8]) -> String {
    let mut out = String::with_capacity(state.len() * 2 + state.len() / 40 + 1);
    for (index, byte) in state.iter().enumerate() {
        if index > 0 && index % 40 == 0 {
            out.push('\n');
        }
        out.push_str(&format!("{byte:02X}"));
    }
    out
}

/// A note of a clip: start and length in beats.
struct Note {
    start: f64,
    length: f64,
    velocity: u8,
}

/// The notes of one MIDI track by key. A note-on is closed by the next note-off of its
/// key; one never closed lasts to `end`.
fn by_key(events: &[(u64, [u8; 3])], beats_per_tick: f64, end: u64) -> BTreeMap<u8, Vec<Note>> {
    let mut keys: BTreeMap<u8, Vec<Note>> = BTreeMap::new();
    let mut open: BTreeMap<u8, Vec<(u64, u8)>> = BTreeMap::new();
    let close = |keys: &mut BTreeMap<u8, Vec<Note>>, key: u8, from: u64, to: u64, velocity: u8| {
        // Live has no note of no length.
        let ticks = to.saturating_sub(from).max(1);
        keys.entry(key).or_default().push(Note { start: from as f64 * beats_per_tick, length: ticks as f64 * beats_per_tick, velocity });
    };
    for (tick, [status, key, velocity]) in events {
        let on = status & 0xF0 == 0x90 && *velocity > 0;
        if on {
            open.entry(*key).or_default().push((*tick, *velocity));
        } else if let Some((from, velocity)) = open.get_mut(key).and_then(|held| if held.is_empty() { None } else { Some(held.remove(0)) }) {
            close(&mut keys, *key, from, *tick, velocity);
        }
    }
    for (key, held) in open {
        for (from, velocity) in held {
            close(&mut keys, key, from, end.max(from), velocity);
        }
    }
    for notes in keys.values_mut() {
        notes.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    keys
}

/// The clip's notes as Live groups them, and the number of the next note.
fn key_tracks(keys: &BTreeMap<u8, Vec<Note>>) -> (String, usize) {
    if keys.is_empty() {
        return ("<KeyTracks />".to_string(), 1);
    }
    let mut out = String::from("<KeyTracks>\n");
    let mut number = 1;
    for (index, (key, notes)) in keys.iter().enumerate() {
        out.push_str(&format!("<KeyTrack Id=\"{index}\">\n<Notes>\n"));
        for note in notes {
            out.push_str(&format!("<MidiNoteEvent Time=\"{}\" Duration=\"{}\" Velocity=\"{}\" OffVelocity=\"64\" NoteId=\"{number}\" />\n", note.start, note.length, note.velocity.clamp(1, 127)));
            number += 1;
        }
        out.push_str(&format!("</Notes>\n<MidiKey Value=\"{key}\" />\n</KeyTrack>\n"));
    }
    out.push_str("</KeyTracks>");
    (out, number)
}

/// The plugin's parameter entries: one per parameter with its value, then empty ones.
fn parameters(plain: &[i32; COUNT], first_number: u32, out: &mut String) {
    for slot in 0..PARAM_SLOTS {
        let numbers = |key: &str, out: &mut String| match key {
            "I" => out.push_str(&slot.to_string()),
            "AT" => out.push_str(&(first_number + 2 * slot as u32).to_string()),
            "MT" => out.push_str(&(first_number + 2 * slot as u32 + 1).to_string()),
            _ => {}
        };
        match params::def(slot).filter(|_| slot < COUNT) {
            Some(def) => fill(PARAM, out, |key, out| match key {
                "PNAME" => out.push_str(&attribute(def.title)),
                "PID" => out.push_str(&def.id.to_string()),
                "MANUAL" => out.push_str(&plain[slot].clamp(def.min, def.max).to_string()),
                "MIN" => out.push_str(&def.min.to_string()),
                "MAX" => out.push_str(&def.max.to_string()),
                other => numbers(other, out),
            }),
            None => fill(PARAM_EMPTY, out, numbers),
        }
    }
    // The pieces end with a line break; the list's closing tag follows on its own line.
    while out.ends_with('\n') {
        out.pop();
    }
}

/// The set as Live reads it: gzip around the XML. Track N has the notes of the MIDI
/// file's note track N (the file's first track being its tempo track) in one clip from
/// the start, and the plugin with tracks[N]'s state. None if the MIDI bytes are not what
/// the export writes: a tempo track and one note track per entry.
pub fn set(midi: &[u8], seconds: f64, tracks: &[SetTrack]) -> Option<Vec<u8>> {
    Some(gzip(xml(midi, seconds, tracks)?.as_bytes()))
}

/// The set's XML, before it is packed.
pub fn xml(midi: &[u8], seconds: f64, tracks: &[SetTrack]) -> Option<String> {
    let found = reaper::notes(midi)?;
    if found.tracks.len() != tracks.len() + 1 || tracks.is_empty() {
        return None;
    }
    let ticks_per_second = found.ticks_per_quarter as f64 * 1_000_000.0 / found.micros_per_quarter as f64;
    // A tempo outside Live's range is brought into it, and the notes keep their times in
    // seconds: a beat is then that much longer or shorter than the file's quarter.
    let file_tempo = 60_000_000.0 / found.micros_per_quarter as f64;
    let tempo = file_tempo.clamp(TEMPO.0, TEMPO.1);
    let beats_per_tick = tempo / file_tempo / found.ticks_per_quarter as f64;
    let last = found.tracks.iter().filter_map(|events| events.last()).map(|event| event.0).max().unwrap_or(0);
    let end = last.max((seconds.max(0.0) * ticks_per_second).ceil() as u64).max(1);

    let mut out = String::with_capacity(HEAD.len() + TAIL.len() + tracks.len() * (TRACK.len() + PARAM_SLOTS * PARAM.len()));
    fill(HEAD, &mut out, |key, out| {
        if key == "NEXT" {
            out.push_str(&(FIRST_NUMBER + STRIDE * tracks.len() as u32).to_string());
        }
    });
    for (index, (track, events)) in tracks.iter().zip(&found.tracks[1..]).enumerate() {
        let first_number = FIRST_NUMBER + STRIDE * index as u32;
        let name = attribute(&track.name);
        let (keys, next_note) = key_tracks(&by_key(events, beats_per_tick, end));
        fill(TRACK, &mut out, |key, out| match key {
            "TRACK" => out.push_str(&(FIRST_TRACK + index).to_string()),
            "NAME" => out.push_str(&name),
            "STATE" => out.push_str(&hex(&track.state)),
            "PARAMS" => parameters(&track.plain, first_number + TRACK_NUMBERS, out),
            "CLIP" => {
                let mut clip = String::new();
                fill(CLIP, &mut clip, |key, out| match key {
                    "NAME" => out.push_str(&name),
                    "END" => out.push_str(&(end as f64 * beats_per_tick).to_string()),
                    "KEYS" => out.push_str(&keys),
                    "NEXTNOTE" => out.push_str(&next_note.to_string()),
                    _ => {}
                });
                out.push_str(clip.trim_end());
            }
            other => {
                if let Some(number) = other.strip_prefix('P').and_then(|number| number.parse::<u32>().ok()) {
                    out.push_str(&(first_number + number).to_string());
                }
            }
        });
    }
    fill(TAIL, &mut out, |key, out| {
        if key == "TEMPO" {
            out.push_str(&tempo.to_string());
        }
    });
    Some(out)
}

/// A gzip file holding `bytes` unpacked (stored blocks), which needs no compressor.
pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    // Deflate, no name, no time, system unknown.
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF];
    let mut blocks = bytes.chunks(0xFFFF).peekable();
    if blocks.peek().is_none() {
        out.extend([1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(block) = blocks.next() {
        let length = block.len() as u16;
        out.push(blocks.peek().is_none() as u8);
        out.extend(length.to_le_bytes());
        out.extend((!length).to_le_bytes());
        out.extend(block);
    }
    out.extend(crc32(bytes).to_le_bytes());
    out.extend((bytes.len() as u32).to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second a quarter; two note tracks, the second with a note never closed.
    fn file() -> Vec<u8> {
        let mut midi = b"MThd".to_vec();
        midi.extend([0, 0, 0, 6, 0, 1, 0, 3, 0x03, 0xE8]);
        for body in [
            &[0x00, 0xFF, 0x51, 0x03, 0x0F, 0x42, 0x40, 0x00, 0xFF, 0x2F, 0x00][..],
            &[0x00, 0x90, 0x3C, 0x64, 0x87, 0x68, 0x80, 0x3C, 0x00, 0x00, 0x90, 0x3C, 0x50, 0x83, 0x74, 0x80, 0x3C, 0x00, 0x00, 0xFF, 0x2F, 0x00][..],
            &[0x00, 0x90, 0x40, 0x64, 0x00, 0xFF, 0x2F, 0x00][..],
        ] {
            midi.extend(b"MTrk");
            midi.extend((body.len() as u32).to_be_bytes());
            midi.extend(body);
        }
        midi
    }

    fn tracks() -> Vec<SetTrack> {
        ["bass <1>", "lead"].iter().map(|name| SetTrack { name: name.to_string(), state: vec![0xAB; 90], plain: params::default_plain() }).collect()
    }

    #[test]
    fn a_set_has_the_notes_and_the_plugin_of_each_track() {
        let text = xml(&file(), 3.0, &tracks()).unwrap();
        for wanted in [
            "<EffectiveName Value=\"bass &lt;1&gt;\" />",
            "<MidiTrack Id=\"20\"",
            "<MidiTrack Id=\"21\"",
            "<MidiNoteEvent Time=\"0\" Duration=\"1\" Velocity=\"100\" OffVelocity=\"64\" NoteId=\"1\" />",
            "<MidiNoteEvent Time=\"1\" Duration=\"0.5\" Velocity=\"80\" OffVelocity=\"64\" NoteId=\"2\" />",
            // Never closed: to the end of the stretch.
            "<MidiNoteEvent Time=\"0\" Duration=\"3\" Velocity=\"100\" OffVelocity=\"64\" NoteId=\"1\" />",
            "<MidiKey Value=\"60\" />",
            "<CurrentEnd Value=\"3\" />",
            "<Manual Value=\"60\" />",
            "<ParameterName Value=\"Chip Model\" />",
        ] {
            assert!(text.contains(wanted), "{wanted} is missing");
        }
        assert_eq!(text.matches(&"AB".repeat(40)).count(), 4);
        assert!(!text.contains('@'), "a key was left unfilled");
        assert_eq!(text.matches("<PluginFloatParameter ").count(), 2 * PARAM_SLOTS);
    }

    #[test]
    fn no_number_occurs_twice_and_every_tag_closes() {
        let text = xml(&file(), 3.0, &tracks()).unwrap();
        let mut numbers = Vec::new();
        let mut open: Vec<&str> = Vec::new();
        for line in text.lines().skip(1) {
            let line = line.trim();
            let name = line.trim_start_matches(['<', '/']).split([' ', '>', '/']).next().unwrap_or("");
            if line.starts_with("</") {
                assert_eq!(open.pop(), Some(name), "{line}");
            } else if !line.ends_with("/>") && line.starts_with('<') {
                open.push(name);
            }
            let numbered = name == "AutomationTarget" || name == "Pointee" || name.ends_with("ModulationTarget") || name.starts_with("ControllerTargets.");
            if let Some(number) = line.split("Id=\"").nth(1).and_then(|rest| rest.split('"').next()).filter(|_| numbered) {
                numbers.push(number.parse::<u32>().unwrap());
            }
        }
        assert!(open.is_empty(), "{open:?}");
        let count = numbers.len();
        let next: u32 = text.split("<NextPointeeId Value=\"").nth(1).and_then(|rest| rest.split('"').next()).unwrap().parse().unwrap();
        assert!(numbers.iter().all(|number| *number < next));
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(numbers.len(), count);
    }

    #[test]
    fn the_pieces_ask_for_the_numbers_the_module_counts() {
        let highest = (0..).take_while(|number| TRACK.contains(&format!("@P{number}@"))).count() as u32;
        assert_eq!(highest, TRACK_NUMBERS);
        assert!(COUNT <= PARAM_SLOTS);
    }

    #[test]
    fn gzip_stores_what_it_is_given() {
        let empty = gzip(&[]);
        assert_eq!(empty, [0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF, 1, 0, 0, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0]);
        let long = vec![7u8; 0xFFFF + 10];
        let packed = gzip(&long);
        assert_eq!(packed.len(), 10 + 5 + 0xFFFF + 5 + 10 + 8);
        assert_eq!(&packed[10..15], [0, 0xFF, 0xFF, 0, 0]);
        assert_eq!(&packed[15 + 0xFFFF..20 + 0xFFFF], [1, 10, 0, 0xF5, 0xFF]);
        assert_eq!(&packed[packed.len() - 4..], (long.len() as u32).to_le_bytes());
    }

    #[test]
    fn what_is_not_the_exports_midi_gives_no_set() {
        assert!(xml(b"hello", 1.0, &tracks()).is_none());
        assert!(xml(&file(), 1.0, &tracks()[..1]).is_none());
        assert!(xml(&file(), 1.0, &[]).is_none());
    }
}
