//! Display data from the audio thread: the newest output samples and envelope levels.
//!
//! One preallocated ring of atomics. The audio thread only stores (no allocation, no
//! lock, no waiting) and never learns whether anyone reads. A reader that falls behind
//! simply sees newer samples: stale data is overwritten, never queued. A read can mix
//! samples from two writes, which a display does not care about.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;

/// Ring length in samples. A power of two.
const RING: usize = 4096;
/// Samples shown across the scope, about 21 ms.
const WINDOW: usize = 1024;
/// The ring is fed at about this rate whatever the host's, so the scope shows the same
/// time span.
const DISPLAY_RATE: u32 = 48_000;
/// Scope height per unit of sample value, in half-heights.
const GAIN: f32 = 1.4;

/// Columns in the scope, one per logical pixel.
pub const SCOPE_COLUMNS: usize = 114;

/// One picture of the monitor.
#[derive(Clone, Copy, PartialEq)]
pub struct Frame {
    /// Lowest and highest level per column, in pixels around the center line, up positive.
    pub scope: [(i8, i8); SCOPE_COLUMNS],
    /// Envelope level per voice, 0..=255.
    pub envelopes: [u8; 3],
    /// The note each voice holds, or [NO_NOTE]: chip by chip, three voices each.
    pub notes: [u8; VOICES],
}

/// What the back of the panel shows of one chip.
#[derive(Clone, Copy, PartialEq)]
pub struct Chip {
    /// The writable registers, $D400 to $D418, as last written.
    pub registers: [u8; REGISTERS],
    /// Envelope level per voice, 0..=255.
    pub envelopes: [u8; 3],
}

impl Chip {
    pub const SILENT: Chip = Chip { registers: [0; REGISTERS], envelopes: [0; 3] };
}

pub const REGISTERS: usize = 25;
pub const CHIPS: usize = VOICES / 3;
pub const NO_NOTE: u8 = 255;
/// Voices that can hold a note: four chips of three.
pub const VOICES: usize = 12;

/// Room for a tune's sound on its way to the audio thread: a third of a second at the
/// highest rate a host runs at.
pub const PREVIEW_RING: usize = 1 << 16;
/// The share of the way to a new level that the tune goes at each sample.
const PREVIEW_GLIDE: f32 = 0.005;

pub struct Monitor {
    /// The other direction too: a tune the editor plays for the user to hear which one
    /// it is. The editor renders it and writes it here; the audio thread adds what it
    /// finds to its output. One writer, one reader, no lock.
    preview: Box<[AtomicU32]>,
    /// Editor: samples written so far.
    preview_written: AtomicUsize,
    /// Audio thread: samples read so far.
    preview_read: AtomicUsize,
    preview_on: AtomicBool,
    /// Editor: where in the written samples the tune now playing starts, and how many
    /// times one was started.
    preview_from: AtomicUsize,
    preview_starts: AtomicU32,
    /// Editor: the level the tune is to have. Audio thread: the one it has got to.
    preview_level: AtomicU32,
    preview_gain: AtomicU32,
    rate: AtomicU32,
    ring: Box<[AtomicU32]>,
    /// Samples stored so far.
    written: AtomicUsize,
    /// Keep one sample in `stride`.
    stride: AtomicU32,
    /// Audio-thread state: input samples since the last one kept.
    phase: AtomicU32,
    envelopes: [AtomicU8; 3],
    notes: [AtomicU8; VOICES],
    /// Chip by chip: the registers, then the envelope levels.
    chips: [[AtomicU8; REGISTERS + 3]; CHIPS],
    /// The other direction: one bit per note held on the editor's keyboard. The audio
    /// thread reads it at the start of each block and plays the differences.
    keys: [AtomicU64; 2],
    /// The grains that sound, as the audio side packs them ([GRAIN_WORDS] words: see
    /// `sid_params::grains::Source::view`); all zero where there are none.
    grains: [AtomicU64; GRAIN_WORDS],
}

/// Words of the grains' picture: one for the whole and one a grain, 24 grains at the most
/// (`sid_params::grains::GRAINS`; a test there holds the two together).
pub const GRAIN_WORDS: usize = 25;

impl Monitor {
    pub fn new() -> Arc<Monitor> {
        Arc::new(Monitor {
            preview: (0..PREVIEW_RING).map(|_| AtomicU32::new(0)).collect(),
            preview_written: AtomicUsize::new(0),
            preview_read: AtomicUsize::new(0),
            preview_on: AtomicBool::new(false),
            preview_from: AtomicUsize::new(0),
            preview_starts: AtomicU32::new(0),
            preview_level: AtomicU32::new(0.7f32.to_bits()),
            preview_gain: AtomicU32::new(0.7f32.to_bits()),
            rate: AtomicU32::new(DISPLAY_RATE),
            ring: (0..RING).map(|_| AtomicU32::new(0)).collect(),
            written: AtomicUsize::new(0),
            stride: AtomicU32::new(1),
            phase: AtomicU32::new(0),
            envelopes: [AtomicU8::new(0), AtomicU8::new(0), AtomicU8::new(0)],
            notes: std::array::from_fn(|_| AtomicU8::new(NO_NOTE)),
            chips: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU8::new(0))),
            keys: [AtomicU64::new(0), AtomicU64::new(0)],
            grains: std::array::from_fn(|_| AtomicU64::new(0)),
        })
    }

    pub fn set_sample_rate(&self, rate: u32) {
        self.rate.store(rate, Ordering::Relaxed);
        self.stride.store(((rate + DISPLAY_RATE / 2) / DISPLAY_RATE).max(1), Ordering::Relaxed);
    }

    /// The rate the audio runs at, as last told.
    pub fn sample_rate(&self) -> u32 {
        self.rate.load(Ordering::Relaxed)
    }

    /// Editor: a tune's sound follows. What an earlier one left is not played.
    pub fn preview_start(&self) {
        self.preview_from.store(self.preview_written.load(Ordering::Relaxed), Ordering::Release);
        self.preview_starts.fetch_add(1, Ordering::Release);
        self.preview_on.store(true, Ordering::Release);
    }

    /// How many times a tune was started: a reader that buffers what it took drops its
    /// buffer when this changes.
    pub fn preview_starts(&self) -> u32 {
        self.preview_starts.load(Ordering::Acquire)
    }

    pub fn preview_playing(&self) -> bool {
        self.preview_on.load(Ordering::Acquire)
    }

    /// Editor: no more of the tune's sound, and what is waiting is not played.
    pub fn preview_stop(&self) {
        self.preview_on.store(false, Ordering::Release);
    }

    /// Editor: the tune's level, 0 to 1. It is applied as the samples are taken, so it is
    /// heard at once and not after what already waits.
    pub fn set_preview_level(&self, level: f32) {
        self.preview_level.store(level.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// Editor: how many samples wait to be played.
    pub fn preview_waiting(&self) -> usize {
        self.preview_written.load(Ordering::Relaxed).wrapping_sub(self.preview_read.load(Ordering::Acquire)).min(PREVIEW_RING)
    }

    /// Editor: hands over samples at [Monitor::sample_rate], as many as there is room
    /// for. Returns how many that was.
    pub fn preview_push(&self, samples: &[f32]) -> usize {
        let written = self.preview_written.load(Ordering::Relaxed);
        let room = PREVIEW_RING - self.preview_waiting();
        let count = samples.len().min(room);
        for (index, sample) in samples[..count].iter().enumerate() {
            self.preview[written.wrapping_add(index) & (PREVIEW_RING - 1)].store(sample.to_bits(), Ordering::Relaxed);
        }
        self.preview_written.store(written.wrapping_add(count), Ordering::Release);
        count
    }

    /// Audio thread: the tune's samples that are due, into `out`. Returns how many there
    /// were; fewer than asked if the editor has not kept up. Never waits, never allocates.
    pub fn preview_take(&self, out: &mut [f32]) -> usize {
        // The start first: it is never past what was written when this reads that.
        let from = self.preview_from.load(Ordering::Acquire);
        let written = self.preview_written.load(Ordering::Acquire);
        let mut read = self.preview_read.load(Ordering::Relaxed);
        // What an earlier tune left before the start of this one is skipped.
        if written.wrapping_sub(read) > written.wrapping_sub(from) {
            read = from;
        }
        let level = f32::from_bits(self.preview_level.load(Ordering::Relaxed));
        if !self.preview_on.load(Ordering::Acquire) {
            // Stopped: what is left is dropped, so the next tune starts clean.
            self.preview_gain.store(level.to_bits(), Ordering::Relaxed);
            self.preview_read.store(written, Ordering::Release);
            return 0;
        }
        let count = written.wrapping_sub(read).min(PREVIEW_RING).min(out.len());
        // A step of the level is spread over some milliseconds.
        let mut gain = f32::from_bits(self.preview_gain.load(Ordering::Relaxed));
        for (index, sample) in out[..count].iter_mut().enumerate() {
            gain += (level - gain) * PREVIEW_GLIDE;
            *sample = gain * f32::from_bits(self.preview[read.wrapping_add(index) & (PREVIEW_RING - 1)].load(Ordering::Relaxed));
        }
        self.preview_gain.store(gain.to_bits(), Ordering::Relaxed);
        self.preview_read.store(read.wrapping_add(count), Ordering::Release);
        count
    }

    /// Audio thread: adds the tune's samples that are due to both sides of a block.
    pub fn preview_mix(&self, left: &mut [f32], right: &mut [f32]) {
        let mut block = [0.0f32; 256];
        let mut done = 0;
        while done < left.len().min(right.len()) {
            let want = (left.len().min(right.len()) - done).min(block.len());
            let count = self.preview_take(&mut block[..want]);
            for (index, sample) in block[..count].iter().enumerate() {
                left[done + index] += sample;
                right[done + index] += sample;
            }
            if count < want {
                return;
            }
            done += count;
        }
    }

    /// Editor: presses or releases a key of the on-screen keyboard.
    pub fn set_key(&self, note: u8, down: bool) {
        let (word, bit) = ((note as usize / 64) & 1, 1u64 << (note % 64));
        if down {
            self.keys[word].fetch_or(bit, Ordering::Relaxed);
        } else {
            self.keys[word].fetch_and(!bit, Ordering::Relaxed);
        }
    }

    /// Editor: releases every key, for when the window goes away.
    pub fn clear_keys(&self) {
        for word in &self.keys {
            word.store(0, Ordering::Relaxed);
        }
    }

    /// Audio thread: the keys held on the on-screen keyboard, one bit per note.
    pub fn keys(&self) -> [u64; 2] {
        [self.keys[0].load(Ordering::Relaxed), self.keys[1].load(Ordering::Relaxed)]
    }

    /// Audio thread: stores the samples just rendered, and the envelope levels and held
    /// notes after them.
    pub fn push(&self, samples: &[f32], envelopes: [u8; 3], notes: [u8; VOICES]) {
        let stride = self.stride.load(Ordering::Relaxed);
        let mut phase = self.phase.load(Ordering::Relaxed);
        let mut written = self.written.load(Ordering::Relaxed);
        for sample in samples {
            phase += 1;
            if phase >= stride {
                phase = 0;
                self.ring[written & (RING - 1)].store(sample.to_bits(), Ordering::Relaxed);
                written = written.wrapping_add(1);
            }
        }
        self.phase.store(phase, Ordering::Relaxed);
        self.written.store(written, Ordering::Release);
        for (slot, level) in self.envelopes.iter().zip(envelopes) {
            slot.store(level, Ordering::Relaxed);
        }
        for (slot, note) in self.notes.iter().zip(notes) {
            slot.store(note, Ordering::Relaxed);
        }
    }

    /// Audio thread: what each chip was last written and how loud its voices are. Stored
    /// whether or not anyone looks, so the view cannot change the sound.
    pub fn push_chips(&self, chips: &[Chip; CHIPS]) {
        for (slots, chip) in self.chips.iter().zip(chips) {
            for (slot, byte) in slots.iter().zip(chip.registers.iter().chain(&chip.envelopes)) {
                slot.store(*byte, Ordering::Relaxed);
            }
        }
    }

    /// Audio thread: the grains that sound. Stored whether or not anyone looks.
    pub fn push_grains(&self, words: &[u64; GRAIN_WORDS]) {
        for (slot, word) in self.grains.iter().zip(words) {
            slot.store(*word, Ordering::Relaxed);
        }
    }

    /// The grains that sound, for the grains page. A grain read while the audio side
    /// writes may be of two moments: it is a picture.
    pub fn grains(&self) -> [u64; GRAIN_WORDS] {
        std::array::from_fn(|index| self.grains[index].load(Ordering::Relaxed))
    }

    /// A count that moves while the audio side runs.
    pub fn heard(&self) -> usize {
        self.written.load(Ordering::Relaxed)
    }

    /// One chip's registers and levels, for the back of the panel.
    pub fn chip(&self, index: usize) -> Chip {
        let Some(slots) = self.chips.get(index) else {
            return Chip::SILENT;
        };
        let byte = |at: usize| slots[at].load(Ordering::Relaxed);
        Chip { registers: std::array::from_fn(byte), envelopes: std::array::from_fn(|voice| byte(REGISTERS + voice)) }
    }

    /// The newest picture, for a scope `half_height` pixels tall either side of center.
    pub fn frame(&self, half_height: i32) -> Frame {
        let end = self.written.load(Ordering::Acquire);
        let mut samples = [0.0f32; 2 * WINDOW];
        for (k, sample) in samples.iter_mut().enumerate() {
            let at = end.wrapping_sub(2 * WINDOW - k) & (RING - 1);
            *sample = f32::from_bits(self.ring[at].load(Ordering::Relaxed));
        }
        // The 6581 output sits on a slowly moving offset: show the wave around its mean.
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        // Start at the newest upward crossing, so a steady note stands still.
        let start = (0..WINDOW).rev().find(|&i| samples[i] < mean && samples[i + 1] >= mean).map_or(WINDOW, |i| i + 1);
        let window = &samples[start..start + WINDOW];

        let half = half_height.clamp(1, 127) as f32;
        let mut scope = [(0i8, 0i8); SCOPE_COLUMNS];
        for (column, slot) in scope.iter_mut().enumerate() {
            let from = column * WINDOW / SCOPE_COLUMNS;
            // One sample into the next column, so neighbours join into a line.
            let to = ((column + 1) * WINDOW / SCOPE_COLUMNS + 1).min(WINDOW);
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for sample in &window[from..to] {
                low = low.min(*sample);
                high = high.max(*sample);
            }
            let pixels = |value: f32| ((value - mean) * GAIN * half).round().clamp(-half, half) as i8;
            *slot = (pixels(low), pixels(high));
        }
        Frame {
            scope,
            envelopes: std::array::from_fn(|voice| self.envelopes[voice].load(Ordering::Relaxed)),
            notes: std::array::from_fn(|voice| self.notes[voice].load(Ordering::Relaxed)),
        }
    }
}
