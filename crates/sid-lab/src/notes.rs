//! The analyzer's notes and instruments as JSON.

use std::fmt::Write as _;

use sid_player::extract::Extractor;
use sid_player::patch::{PitchProg, PitchStep, PulseProg, Swell, TableEnd};
use sid_player::song::Song;

pub struct Search {
    extractor: Extractor,
}

impl Search {
    pub fn new(bytes: &[u8], subsong: u32, seconds: f64) -> Result<Search, String> {
        Ok(Search { extractor: Extractor::new(bytes, subsong, seconds, 0)? })
    }

    pub fn step(&mut self, frames: u32) -> f64 {
        self.extractor.step(frames) as f64
    }

    pub fn finish(self) -> Result<Song, String> {
        self.extractor.finish_song()
    }
}

pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' | '\\' => out.extend(['\\', character]),
            control if (control as u32) < 0x20 => out.push(' '),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Comma-separated, for a JSON list.
fn list<T>(items: impl IntoIterator<Item = T>, write: impl Fn(T) -> String) -> String {
    items.into_iter().map(write).collect::<Vec<_>>().join(",")
}

/// `patches`: name, the line a .sidpatch bank has for it, how many notes it plays, envelope,
/// waveform steps as [control, calls], pulse as [kind, values...], pitch steps as [0, cents
/// from the note] or [1, frequency register] with how they end as [kind, values...] (a
/// vibrato that grows has no steps: ["swell", delay, low, high, start, cents, register steps
/// it grows by a call, calls it grows for]), filter
/// as [mode, cutoff, resonance] and cut as [calls after the note-off, envelope registers].
/// `notes`: [start cycle, end cycle, voice, MIDI note or -1, cents off it, patch or -1, tied,
/// starts a pitch movement of its own, starts all of its programs under the held gate, chip (0 the first)].
pub fn json(song: &Song) -> String {
    // "busy": notes a second on a chip where a tune played with notes has fewer, else 0.
    let mut out = format!("{{\"frame\":{},\"end\":{},\"busy\":{:.0},\"patches\":[", song.frame_cycles, song.duration_cycles, song.too_many_notes().unwrap_or(0.0));
    let counts = song.note_counts();
    out += &list(song.patches.iter().zip(counts), |(patch, count)| {
        let pulse = match patch.pulse {
            PulseProg::None => "[\"none\"]".to_string(),
            PulseProg::Const(width) => format!("[\"fixed\",{width}]"),
            PulseProg::Sweep { start, delta } => format!("[\"sweep\",{start},{delta}]"),
            PulseProg::Wrap { start, delta } => format!("[\"wrap\",{start},{delta}]"),
            PulseProg::Pwm { lo, hi, delta } => format!("[\"swing\",{lo},{hi},{delta}]"),
        };
        let (steps, end) = match &patch.pitch {
            PitchProg::Table { steps, end } => {
                let steps = list(steps, |step| match step {
                    PitchStep::Rel(cents) => format!("[0,{cents}]"),
                    PitchStep::Abs(register) => format!("[1,{register}]"),
                });
                let end = match end {
                    TableEnd::Hold => "[\"hold\"]".to_string(),
                    TableEnd::Loop(from) => format!("[\"loop\",{from}]"),
                    TableEnd::Slide { step, frames } => format!("[\"slide\",{step},{frames}]"),
                };
                (steps, end)
            }
            PitchProg::Swell(Swell { delay, low, high, start, depth, growth, frames }) => {
                (String::new(), format!("[\"swell\",{delay},{low},{high},{start},{depth},{},{frames}]", *growth as f64 / 16.0))
            }
            // The extractor writes every other movement as a table.
            _ => (String::new(), "[\"hold\"]".to_string()),
        };
        let filter = patch.filter.as_ref().map_or("null".to_string(), |filter| format!("[{},{},{}]", filter.mode, filter.fc, filter.res));
        let cut = patch.cut.map_or("null".to_string(), |(calls, value)| format!("[{calls},{value}]"));
        format!(
            "{{\"name\":{},\"line\":{},\"count\":{count},\"adsr\":{},\"wave\":[{}],\"pulse\":{pulse},\"steps\":[{steps}],\"end\":{end},\"filter\":{filter},\"cut\":{cut}}}",
            quoted(&patch.name),
            quoted(&patch.to_line()),
            patch.adsr,
            list(&patch.wave, |(control, calls)| format!("[{control},{calls}]")),
        )
    });
    out += "],\"notes\":[";
    for (index, note) in song.notes.iter().enumerate() {
        let _ = write!(
            out,
            "{}[{},{},{},{},{},{},{},{},{},{}]",
            if index > 0 { "," } else { "" },
            note.start_cycle,
            note.end_cycle,
            note.voice,
            note.root.map_or(-1, i32::from),
            note.tuning_cents,
            note.patch.map_or(-1, |patch| patch as i32),
            note.tied as u8,
            note.restarts as u8,
            note.restruck as u8,
            note.chip,
        );
    }
    out + "]}"
}
