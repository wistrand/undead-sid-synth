//! What an instrument does that its patch cannot hold, measured in the recording: whether
//! the filter's cutoff moves with an instrument's notes (a filter program of its own) or
//! with the song, and what a voice with ring modulation or hard sync is modulated by.
//! Neither is in a `.sidpatch` line or a register program yet; this says how often and how.

use std::collections::HashMap;
use std::fmt::Write as _;

use sid_core::RegWrite;
use sid_player::song::Song;

/// Calls of the player compared from each note-on: a filter table that restarts with the
/// note shows in that many.
const CURVE: usize = 8;
/// The longest stretch of a note looked at for its filter.
const WINDOW: usize = 32;
/// The share of an instrument's notes that must start the same cutoff curve for the filter
/// to count as the instrument's.
const SAME: f64 = 0.6;

/// The registers at the end of every call of the player, from the tune's writes. A call's
/// writes come close together near `shift` into it ([crate::replay::shift]): the calls are
/// cut half a call away from there.
fn calls(song: &Song, writes: &[RegWrite], frame: u64, shift: u64) -> (Vec<[u8; 25]>, u64) {
    let base = (shift + frame - frame / 2) % frame;
    let count = (song.duration_cycles / frame + 1) as usize;
    let mut out = Vec::with_capacity(count);
    let (mut registers, mut next) = ([0u8; 25], 0);
    for call in 0..count as u64 {
        let end = call * frame + base + frame;
        while let Some(write) = writes.get(next).filter(|write| write.cycle < end) {
            if let Some(register) = registers.get_mut(write.addr as usize) {
                *register = write.val;
            }
            next += 1;
        }
        out.push(registers);
    }
    (out, base)
}

fn freq(registers: &[u8; 25], voice: usize) -> u16 {
    registers[voice * 7] as u16 | (registers[voice * 7 + 1] as u16) << 8
}
fn cutoff(registers: &[u8; 25]) -> u16 {
    (registers[22] as u16) << 3 | (registers[21] as u16 & 7)
}

/// The modal key and how many have it.
fn modal<K: std::hash::Hash + Eq + Clone>(keys: &[K]) -> Option<(K, usize)> {
    let mut counts: HashMap<&K, usize> = HashMap::new();
    for key in keys {
        *counts.entry(key).or_default() += 1;
    }
    counts.into_iter().max_by_key(|(_, count)| *count).map(|(key, count)| (key.clone(), count))
}

pub struct FilterOf {
    pub patch: usize,
    /// Notes that started with their voice going through the filter.
    pub notes: usize,
    /// Of those long enough to compare, the share that start the most common curve.
    pub same: f64,
    /// Whether that curve moves: a filter program of the instrument's own.
    pub moves: bool,
    /// The curve as absolute cutoffs (`absolute`) or as steps from the note-on's.
    pub curve: Vec<i32>,
    pub absolute: bool,
}

pub struct RingOf {
    pub patch: usize,
    pub ring: bool,
    pub sync: bool,
    /// Calls of its notes with the bit set.
    pub calls: usize,
    /// The modulator's pitch from the carrier's in semitones, the most common, and its share.
    pub interval: Option<i32>,
    pub interval_share: f64,
    /// The modulator's frequency register, the most common, and its share: a modulator at
    /// one pitch whatever the note.
    pub fixed: u16,
    pub fixed_share: f64,
    /// The share of calls where the modulator's frequency is 0: no modulation heard.
    pub stopped: f64,
    /// The share of calls where the modulator's gate is on: it plays notes of its own.
    pub gated: f64,
}

pub struct Moves {
    /// Calls with a voice going through a filter mode, and of those, calls where the cutoff
    /// moved, and of those, calls inside the notes of an instrument whose filter moves.
    pub filtered: usize,
    pub moving: usize,
    pub explained: usize,
    pub filters: Vec<FilterOf>,
    pub rings: Vec<RingOf>,
}

pub fn measure(song: &Song, writes: &[RegWrite], shift: u64) -> Moves {
    let frame = (song.frame_cycles as u64).max(1);
    let (calls, base) = calls(song, writes, frame, shift % frame);
    let call_of = |cycle: u64| ((cycle + frame - base) / frame).saturating_sub(1) as usize;
    let filtered_at = |c: usize| calls.get(c).is_some_and(|r| r[23] & 7 != 0 && r[24] & 0x70 != 0);
    let moved_at = |c: usize| c > 0 && filtered_at(c) && cutoff(&calls[c]) != cutoff(&calls[c - 1]);

    let mut explained = vec![false; calls.len()];
    let mut filters = Vec::new();
    let mut rings = Vec::new();
    for patch in 0..song.patches.len() {
        // The filter: the curve from each note-on, where the voice goes through it.
        let (mut notes, mut absolute, mut relative, mut windows) = (0, Vec::new(), Vec::new(), Vec::new());
        // Ring and sync.
        let (mut ring, mut sync, mut ring_calls) = (false, false, 0usize);
        let (mut intervals, mut fixed, mut stopped, mut gated) = (Vec::new(), Vec::new(), 0usize, 0usize);
        for note in song.notes.iter().filter(|note| note.patch == Some(patch)) {
            let (first, last) = (call_of(note.start_cycle).min(calls.len().saturating_sub(1)), call_of(note.end_cycle).min(calls.len().saturating_sub(1)));
            let voice = note.voice as usize % 3;
            if !note.tied && filtered_at(first) && calls[first][23] >> voice & 1 != 0 {
                notes += 1;
                let length = (last + 1).saturating_sub(first).min(WINDOW);
                windows.push((first, length));
                if length >= CURVE {
                    let curve: Vec<i32> = (0..CURVE).map(|i| cutoff(&calls[first + i]) as i32).collect();
                    relative.push(curve.iter().map(|value| value - curve[0]).collect::<Vec<_>>());
                    absolute.push(curve);
                }
            }
            let modulator = (voice + 2) % 3;
            for registers in &calls[first..=last.max(first)] {
                let control = registers[voice * 7 + 4];
                let (r, s) = (control & 0x14 == 0x14, control & 0x02 != 0 && control & 0xF0 != 0);
                if !(r || s) {
                    continue;
                }
                ring |= r;
                sync |= s;
                ring_calls += 1;
                let (carrier, source) = (freq(registers, voice), freq(registers, modulator));
                fixed.push(source);
                if source == 0 {
                    stopped += 1;
                } else if carrier > 0 {
                    intervals.push((12.0 * (source as f64 / carrier as f64).log2()).round() as i32);
                }
                if registers[modulator * 7 + 4] & 1 != 0 {
                    gated += 1;
                }
            }
        }
        if notes >= 4 {
            let compared = absolute.len().max(1) as f64;
            let by_absolute = modal(&absolute);
            let by_relative = modal(&relative);
            let a = by_absolute.as_ref().map_or(0, |(_, count)| *count);
            let r = by_relative.as_ref().map_or(0, |(_, count)| *count);
            let (curve, count, is_absolute) = if a >= r { (by_absolute.map(|(c, _)| c).unwrap_or_default(), a, true) } else { (by_relative.map(|(c, _)| c).unwrap_or_default(), r, false) };
            let same = count as f64 / compared;
            let moves = curve.windows(2).any(|pair| pair[0] != pair[1]);
            if same >= SAME && moves {
                for (first, length) in &windows {
                    for flag in explained.iter_mut().skip(*first).take(*length) {
                        *flag = true;
                    }
                }
            }
            filters.push(FilterOf { patch, notes, same, moves, curve, absolute: is_absolute });
        }
        if ring_calls > 0 {
            let of = ring_calls as f64;
            let (interval, count) = modal(&intervals).map_or((None, 0), |(interval, count)| (Some(interval), count));
            let (source, sources) = modal(&fixed).unwrap_or((0, 0));
            rings.push(RingOf {
                patch,
                ring,
                sync,
                calls: ring_calls,
                interval,
                interval_share: count as f64 / of,
                fixed: source,
                fixed_share: sources as f64 / of,
                stopped: stopped as f64 / of,
                gated: gated as f64 / of,
            });
        }
    }
    let filtered = (0..calls.len()).filter(|c| filtered_at(*c)).count();
    let moving = (0..calls.len()).filter(|c| moved_at(*c)).count();
    let explained = (0..calls.len()).filter(|c| moved_at(*c) && explained[*c]).count();
    Moves { filtered, moving, explained, filters, rings }
}

impl Moves {
    /// `filter`: calls filtered, calls the cutoff moved in, of those how many lie in the notes of an
    /// instrument whose filter moves, and per instrument [patch, notes, share that start the same
    /// curve, whether it moves, absolute or not, the curve]. `rings`: per instrument [patch, ring,
    /// sync, calls, interval or null, its share, modulator frequency, its share, share stopped,
    /// share gated].
    pub fn json(&self) -> String {
        let mut out = format!("{{\"filter\":{{\"calls\":{},\"moving\":{},\"explained\":{},\"patches\":[", self.filtered, self.moving, self.explained);
        for (i, f) in self.filters.iter().enumerate() {
            let curve: Vec<String> = f.curve.iter().map(i32::to_string).collect();
            let _ = write!(out, "{}[{},{},{:.3},{},{},[{}]]", if i > 0 { "," } else { "" }, f.patch, f.notes, f.same, f.moves, f.absolute, curve.join(","));
        }
        out += "]},\"rings\":[";
        for (i, r) in self.rings.iter().enumerate() {
            let interval = r.interval.map_or("null".to_string(), |v| v.to_string());
            let _ = write!(out, "{}[{},{},{},{},{},{:.3},{},{:.3},{:.3},{:.3}]", if i > 0 { "," } else { "" }, r.patch, r.ring, r.sync, r.calls, interval, r.interval_share, r.fixed, r.fixed_share, r.stopped, r.gated);
        }
        out += "]}";
        out
    }
}
